//! What comes after a dot, between `[` and `]`, and after `$`.

use super::fit::{Fit, list_item};
use super::notes::Use;
use super::world::{self, Language, MemberKind};
use super::{Checker, linq};
use crate::ast::*;
use crate::source::{Span, closest};
use crate::types::{ClassId, Signature, Type};
use std::sync::Arc;

impl Checker<'_, '_> {
    /// The type a member has when it's used as a value.
    pub(super) fn member_type(&self, member: &world::Member) -> Type {
        match &member.kind {
            MemberKind::Field(f) => f.ty.clone(),
            MemberKind::Constant(ty) => ty.clone(),
            MemberKind::Enum(id) => Type::Name(Arc::new(Type::Enum(*id))),
            MemberKind::Signal(parameters) => Type::Signal(Arc::new(parameters.iter().map(|p| p.ty.clone()).collect())),
            MemberKind::Function(f) => Type::Function(Arc::new(Signature {
                parameters: f.parameters.iter().map(|p| p.ty.clone()).collect(),
                needed: f.parameters.iter().filter(|p| !p.optional).count(),
                gives: f.gives.clone(),
            })),
        }
    }

    pub(super) fn use_member(&mut self, value: &Value, member: world::Member, state: Option<String>) -> Type {
        let ty = self.member_type(&member);
        self.note().uses.insert(value.id, Use::Member { member: Box::new(member), state });
        ty
    }

    pub(super) fn check_access(&mut self, member: &world::Member, span: Span) {
        let Some(owner) = member.owner else { return };
        let allowed = match member.access {
            Access::Public => true,
            Access::Private => self.class == Some(owner),
            Access::Protected => self.class.is_some_and(|c| self.world.is_built_on(c, owner)),
        };
        if !allowed {
            let word = if member.access == Access::Private { "private" } else { "protected" };
            self.error(span, format!("{} is {word} in {}", member.name, self.world.class_name(owner)));
        }
    }

    /// A class from another namespace needs a `using`.
    pub(super) fn check_visible(&mut self, ty: &Type, span: Span) {
        let Type::Class(class) = ty.solid() else {
            if let Type::List(item) = ty.solid() {
                self.check_visible(&item, span);
            }
            return;
        };
        let Some(needed) = self.world.needed_using(class, self.file) else { return };
        if !self.text(span).starts_with(needed) {
            self.error(span, format!("{} is in {needed}: add using {needed};", self.world.class_name(class)));
        }
    }

    pub(super) fn member(&mut self, value: &Value, target: &Value, name: &Name, safe: bool) -> Type {
        if matches!(target.kind, ValueKind::Base) {
            return self.base_member(value, name);
        }
        self.asked = safe.then_some(target.id);
        let called = self.called.take();
        let ty = self.value(target, None);
        (self.asked, self.called) = (None, called);
        let skipped = chain(target) == Some(true);
        if name.text.is_empty() || ty.is_unknown() {
            // A node of a script that stands in no scene yet: what every node has is known all the same.
            let node = self.world.godot_class("Node").filter(|_| matches!(target.kind, ValueKind::Node { .. }));
            let Some(node) = node.filter(|n| self.world.member(*n, &name.text).is_some()) else { return Type::Unknown };
            return when_reached(self.class_member(value, node, name, false), safe || skipped);
        }
        let mut solid = ty.solid();
        match &ty {
            Type::Variant => {
                self.error(target.span, format!("{} could be anything: check its type first", self.short_text(target)));
                return Type::Unknown;
            }
            Type::Null => {
                self.error(target.span, "null has nothing in it");
                return Type::Unknown;
            }
            Type::Void => {
                self.error(target.span, format!("{} gives nothing back", self.short_text(target)));
                return Type::Unknown;
            }
            Type::Nullable(_) if !safe && !skipped => {
                self.error(target.span, format!("{} can be null", self.short_text(target)));
            }
            _ => {}
        }
        if let Type::Name(inner) = &solid {
            solid = (**inner).clone();
            return self.type_member(value, &solid, name);
        }
        if self.flow.destroyed.is_empty() {
        } else if let Some(path) = self.path(target).filter(|p| self.flow.destroyed.contains(p)) {
            self.flow.destroyed.remove(&path);
            self.warn(target.span, "just_destroyed", format!("{} was just destroyed", self.short_text(target)));
        }
        when_reached(self.member_of(value, &solid, name), safe || skipped)
    }

    /// A member of an object or value.
    fn member_of(&mut self, value: &Value, target: &Type, name: &Name) -> Type {
        match target {
            Type::Class(class) => self.class_member(value, *class, name, false),
            _ => {
                if list_item(target).is_some() && linq::NAMES.contains(&name.text.as_str()) {
                    let special = linq::NAMES.iter().find(|n| **n == name.text).expect("checked above");
                    if self.called != Some(value.id) {
                        self.error(name.span, format!("{special} isn't called: add ( )"));
                    }
                    self.note().uses.insert(value.id, Use::Special(special));
                    return Type::Unknown;
                }
                let Some(ty) = self.value_member(target, &name.text) else {
                    let what = if matches!(target, Type::Function(_)) { "a function".into() } else { self.world.type_name(target) };
                    let known = godot_value(target).and_then(|v| self.world.godot.values.get(v));
                    let hint = known.and_then(|v| csharp_name(&name.text).iter().find(|n| v.members.contains_key(**n)));
                    let hint = hint.map(|n| format!(", did you mean {n}?"));
                    let hint = hint.unwrap_or_else(|| near(&name.text, known.iter().flat_map(|v| v.members.keys().copied())));
                    self.error(name.span, format!("{what} has no \"{}\"{hint}", name.text));
                    return Type::Unknown;
                };
                self.note().uses.insert(value.id, Use::ValueMember);
                ty
            }
        }
    }

    /// The members of Godot's values, with the right types filled in for lists and dictionaries.
    pub(super) fn value_member(&self, target: &Type, name: &str) -> Option<Type> {
        // `died.emit` without a call, for `.connect(died.emit)` and `.bind`: it takes what the signal sends.
        if let (Type::Signal(sent), "emit") = (target, name) {
            return Some(Type::Function(Arc::new(Signature { parameters: sent.to_vec(), needed: sent.len(), gives: Type::Void })));
        }
        let member = self.world.godot.values.get(godot_value(target)?)?.members.get(name)?;
        let ty = self.member_type(&world::from_godot(name, None, member));
        let Type::Function(signature) = &ty else { return Some(ty) };
        let mut signature = (**signature).clone();
        match target {
            Type::List(item) => typed_list(&mut signature, name, item, target),
            Type::Dictionary(pair) => typed_dictionary(&mut signature, name, pair, target),
            _ => {}
        }
        Some(Type::Function(Arc::new(signature)))
    }

    fn class_member(&mut self, value: &Value, class: ClassId, name: &Name, is_static: bool) -> Type {
        if name.text == "state" && !self.world.state_names(class).is_empty() {
            self.note().uses.insert(value.id, Use::CurrentState);
            return Type::Value("state");
        }
        let Some(member) = self.world.member(class, &name.text) else {
            if !self.world.is_open(class) {
                self.no_member(class, name, value);
            }
            return Type::Unknown;
        };
        self.check_access(&member, name.span);
        self.used.insert((member.owner.unwrap_or(class), name.text.clone()));
        if is_static && !member.is_static {
            let what = if matches!(member.kind, MemberKind::Function(_)) { "is not static" } else { "belongs to each object" };
            // A plain Node is what the scripts that every scene shares are made of.
            let shared = self.world.parent_godot_class(class).is_some_and(|g| self.world.class_name(g) == "Node");
            let autoload = if shared { format!(", or make {} an autoload", self.world.class_name(class)) } else { String::new() };
            let object = self.world.a(&Type::Class(class));
            self.error(name.span, format!("{} {what}: you need {object} to use it{autoload}", name.text));
        }
        self.use_member(value, member, None)
    }

    fn no_member(&mut self, class: ClassId, name: &Name, value: &Value) {
        // What follows says what was meant: a call needs a function.
        let after = &self.world.project.sources[self.file].text[value.span.end as usize..];
        let what = if after.starts_with('(') { "function" } else { "field" };
        let habit = self.world.parent_godot_class(class).is_some_and(|g| self.world.godot.callback(g, &name.text).is_some());
        let hint = if habit {
            ": Godot calls that one itself".to_string()
        } else {
            near(&name.text, self.world.member_names(class).iter().map(|n| n.as_str()))
        };
        self.error(name.span, format!("{} has no {what} \"{}\"{hint}", self.world.class_name(class), name.text));
    }

    /// `Kind.Food`, `Zombie.Dead`, `Vector3.ZERO`
    fn type_member(&mut self, value: &Value, target: &Type, name: &Name) -> Type {
        match target {
            Type::Class(class) => {
                if self.world.state_names(*class).contains(&name.text.as_str()) {
                    self.note().uses.insert(value.id, Use::State(name.text.clone()));
                    return Type::Value("state");
                }
                self.class_member(value, *class, name, true)
            }
            Type::Enum(id) => {
                let e = self.world.enumeration(*id);
                self.note().uses.insert(value.id, Use::ValueMember);
                if e.values.contains(&name.text) {
                    return Type::Enum(*id);
                }
                let gives = match name.text.as_str() {
                    "values" => Type::list(target.clone()),
                    "keys" => Type::list(Type::Text),
                    "size" => Type::Int,
                    _ => {
                        let hint = near(&name.text, e.values.iter().map(|v| v.as_str()));
                        self.error(name.span, format!("{} has no value \"{}\"{hint}", e.name, name.text));
                        return Type::Unknown;
                    }
                };
                Type::Function(Arc::new(Signature { parameters: Vec::new(), needed: 0, gives }))
            }
            Type::Unknown => Type::Unknown,
            _ => {
                let godot_name = if *target == Type::Text { "String".to_string() } else { self.world.type_name(target) };
                let known = self.world.godot.values.get(godot_name.as_str());
                let member = known.and_then(|v| v.members.get(name.text.as_str()));
                let member = member.map(|m| world::from_godot(&name.text, None, m)).filter(|m| m.is_static);
                let Some(member) = member else {
                    let hint = near(&name.text, known.iter().flat_map(|v| v.members.keys().copied()));
                    self.error(name.span, format!("{} has no \"{}\"{hint}", self.world.type_name(target), name.text));
                    return Type::Unknown;
                };
                self.note().uses.insert(value.id, Use::ValueMember);
                self.member_type(&member)
            }
        }
    }

    /// `base.take_damage`: the parent's version.
    fn base_member(&mut self, value: &Value, name: &Name) -> Type {
        let Some(class) = self.class else { return Type::Unknown };
        if let Some(state) = self.state.clone() {
            let parents = self.world.state(class, &state);
            let found = parents.into_iter().filter(|(c, _)| *c != class).find_map(|(_, s)| s.members.get(&name.text)).cloned();
            if let Some(member) = found {
                return self.use_member(value, member, Some(state));
            }
        }
        let Some(parent) = self.world.parent(class) else { return Type::Unknown };
        let Some(member) = self.world.member(parent, &name.text) else {
            self.error(name.span, format!("{} has no function \"{}\"", self.world.class_name(parent), name.text));
            return Type::Unknown;
        };
        self.check_access(&member, name.span);
        self.used.insert((member.owner.unwrap_or(parent), name.text.clone()));
        match &member.kind {
            MemberKind::Function(function) if function.is_abstract => {
                self.error(
                    name.span,
                    format!("{} is abstract in {}, so there is nothing to call", name.text, self.world.class_name(parent)),
                );
            }
            MemberKind::Function(_) => {}
            _ => self.error(value.span, format!("write {} without base", name.text)),
        }
        self.use_member(value, member, None)
    }

    pub(super) fn index(&mut self, target: &Value, index: &Value) -> Type {
        let skipped = chain(target) == Some(true);
        let found = self.item_of(target, index, skipped);
        if skipped { found.nullable() } else { found }
    }

    fn item_of(&mut self, target: &Value, index: &Value, skipped: bool) -> Type {
        let ty = self.value(target, None);
        if ty.is_nullable() && ty != Type::Variant && !skipped {
            self.error(target.span, format!("{} can be null", self.short_text(target)));
        }
        match ty.solid() {
            Type::Unknown => {
                self.value(index, None);
                Type::Unknown
            }
            Type::Dictionary(pair) => {
                self.give(index, &pair.0, "the key");
                pair.1.clone()
            }
            Type::Variant => {
                self.value(index, None);
                self.error(target.span, format!("{} could be anything: check its type first", self.short_text(target)));
                Type::Unknown
            }
            solid => {
                let item = list_item(&solid).or_else(|| match &solid {
                    Type::Text => Some(Type::Text),
                    Type::Value(name) => self.world.godot.values.get(name).and_then(|v| v.item.clone()),
                    _ => None,
                });
                let Some(item) = item else {
                    self.value(index, None);
                    self.error(target.span, format!("{} is {}, not a list", self.short_text(target), self.world.a(&ty)));
                    return Type::Unknown;
                };
                self.give(index, &Type::Int, "the place in a list");
                item
            }
        }
    }

    // Nodes in the scene

    /// `$HUD/Timer`: looks into every scene that uses this class. `optional` allows it to be missing in some.
    pub(super) fn node(&mut self, span: Span, path: &str, unique: bool, expected: Option<&Type>, optional: bool) -> Type {
        let optional = optional || expected.is_some_and(|t| t.is_nullable() && *t != Type::Variant);
        let finish = |ty: Type| if optional { ty.nullable() } else { ty };
        let wanted = expected.map(|t| t.solid()).filter(|t| t.class().is_some());
        let sign = if unique { "%" } else { "$" };
        if !self.is_node() {
            self.error(span, format!("{sign} needs a class that is a node"));
            return Type::Unknown;
        }
        if self.function.is_static {
            self.error(span, format!("a static function can't use {sign}{path}"));
        }
        let class = self.class.expect("a node is a class");
        let mut found: Option<Type> = None;
        for (scene, at) in self.world.scenes_with(class) {
            let short = scene.rsplit('/').next().unwrap_or(&scene).to_string();
            let target = if unique { self.world.unique_node(&scene, path) } else { world::resolve_path(&at, path) };
            // Above the root of this scene: that depends on where the scene is put.
            let Some(target) = target else {
                if unique && self.world.knows_scene(&scene) && !optional {
                    self.error(span, format!("{short} has no unique node \"{path}\""));
                }
                continue;
            };
            let Some(node) = self.world.node_class(&scene, &target) else {
                if self.world.knows_scene(&scene) && !optional {
                    self.error(span, format!("{short} has no node \"{path}\""));
                }
                continue;
            };
            let node = Type::Class(node);
            if let Some(wanted) = &wanted
                && self.fit(&node, wanted) != Fit::Yes
            {
                self.error(span, format!("{sign}{path} is {}, not {} ({short})", self.world.a(&node), self.world.a(wanted)));
                return finish(wanted.clone());
            }
            found = Some(match found {
                Some(before) => self.shared(&before, &node).unwrap_or(node),
                None => node,
            });
        }
        // In no scene, or in an imported one that can't be read: anything could be there.
        finish(found.or(wanted).unwrap_or(Type::Unknown))
    }

    // Used by the class checks

    pub(super) fn language(&self, class: ClassId) -> Option<Language> {
        self.world.script(class).map(|c| c.language)
    }
}

/// What Godot calls the type of a value.
fn godot_value(ty: &Type) -> Option<&'static str> {
    Some(match ty {
        Type::Text => "String",
        Type::List(_) => "Array",
        Type::Dictionary(_) => "Dictionary",
        Type::Int => "int",
        Type::Float => "float",
        Type::Bool => "bool",
        Type::Signal(_) => "Signal",
        Type::Function(_) => "Callable",
        Type::Value(name) => name,
        _ => return None,
    })
}

/// What Godot calls something that C# has under a quite different name.
fn csharp_name(name: &str) -> &'static [&'static str] {
    match name {
        "Add" => &["append"],
        "AddRange" => &["append_array"],
        "Count" | "Length" => &["size", "length"],
        "Contains" | "ContainsKey" => &["has", "contains"],
        "IndexOf" => &["find"],
        "Remove" => &["erase"],
        _ => &[],
    }
}

/// The end of a message about a mistyped name.
fn near<'a>(name: &str, known: impl IntoIterator<Item = &'a str>) -> String {
    closest(name, known).map(|k| format!(", did you mean {k}?")).unwrap_or_default()
}

/// What a member gives. After a `?.` it is null when there was nothing to reach it on.
fn when_reached(found: Type, safe: bool) -> Type {
    if safe && !matches!(found, Type::Void | Type::Function(_) | Type::Signal(_)) { found.nullable() } else { found }
}

/// Whether a `?.` comes earlier in the same chain, so the rest is skipped with it.
pub(super) fn chain(value: &Value) -> Option<bool> {
    match &value.kind {
        ValueKind::Member { target, safe, .. } => Some(*safe || chain(target).unwrap_or(false)),
        ValueKind::Call { function, .. } => chain(function),
        ValueKind::Index { target, .. } => chain(target),
        _ => None,
    }
}

/// Godot's list functions take and give anything: these know what is in the list.
fn typed_list(signature: &mut Signature, name: &str, item: &Type, list: &Type) {
    let test = |parameters: Vec<Type>, gives| Type::Function(Arc::new(Signature { needed: parameters.len(), parameters, gives }));
    match name {
        "append" | "push_back" | "push_front" | "has" | "erase" | "find" | "rfind" | "count" | "fill" => {
            signature.parameters[0] = item.clone()
        }
        "insert" | "set" => signature.parameters[1] = item.clone(),
        "append_array" | "assign" => signature.parameters[0] = list.clone(),
        "get" | "front" | "back" | "pop_back" | "pop_front" | "pop_at" | "min" | "max" => signature.gives = item.clone(),
        "pick_random" => signature.gives = item.clone().nullable(),
        "duplicate" | "slice" => signature.gives = list.clone(),
        "filter" => {
            signature.parameters[0] = test(vec![item.clone()], Type::Bool);
            signature.gives = list.clone();
        }
        "find_custom" | "rfind_custom" => signature.parameters[0] = test(vec![item.clone()], Type::Bool),
        "map" => signature.parameters[0] = test(vec![item.clone()], Type::Unknown),
        "sort_custom" => signature.parameters[0] = test(vec![item.clone(), item.clone()], Type::Bool),
        _ => {}
    }
}

fn typed_dictionary(signature: &mut Signature, name: &str, pair: &(Type, Type), dictionary: &Type) {
    match name {
        "keys" => signature.gives = Type::list(pair.0.clone()),
        "values" => signature.gives = Type::list(pair.1.clone()),
        "get" => {
            signature.parameters = vec![pair.0.clone(), pair.1.clone()];
            signature.gives = pair.1.clone().nullable();
        }
        "get_or_add" => {
            signature.parameters = vec![pair.0.clone(), pair.1.clone()];
            signature.gives = pair.1.clone();
        }
        "has" | "erase" => signature.parameters[0] = pair.0.clone(),
        "set" => signature.parameters = vec![pair.0.clone(), pair.1.clone()],
        "duplicate" | "merged" => signature.gives = dictionary.clone(),
        _ => {}
    }
}
