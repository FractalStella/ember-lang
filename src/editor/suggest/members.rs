//! What comes after a dot.

use super::{FIRST, Item, Kind};
use crate::ast::{Access, ValueKind};
use crate::check::linq;
use crate::check::notes::Use;
use crate::check::world::{Language, Member, MemberKind, from_godot};
use crate::editor::View;
use crate::editor::help;
use crate::editor::names::value_name;
use crate::editor::place::Place;
use crate::editor::{Edit, each_value};
use crate::source::Span;
use crate::types::{ClassId, Type};

/// What stands before the dot.
struct Target {
    ty: Type,
    is_base: bool,
    is_this: bool,
}

impl View<'_, '_> {
    pub(super) fn after_dot(&self, file: usize, place: &Place) -> Vec<Item> {
        let dot = place.token(0).expect("asked because of this dot").span;
        let Some(target) = self.target(file, dot) else { return self.in_namespace(file, place) };
        let is_when = self.is_when(place);
        let can_be_null = matches!(target.ty, Type::Nullable(_)) && dot.end - dot.start == 1;
        let (ty, is_type) = match target.ty.solid() {
            Type::Name(inner) => ((*inner).clone(), true),
            ty => (ty, false),
        };
        let mut items = match &ty {
            Type::Class(class) => self.class_members(*class, place, &target, is_type),
            Type::Enum(id) if is_type => {
                let mut items: Vec<Item> =
                    self.world().enumeration(*id).values.iter().map(|v| Item::new(v, Kind::EnumValue, "", FIRST)).collect();
                items.extend(
                    [("values", "every value"), ("keys", "every name"), ("size", "how many")]
                        .map(|(name, what)| Item::new(name, Kind::Function, what, FIRST + 1)),
                );
                items
            }
            _ => self.value_members(&ty, is_type),
        };
        if is_when {
            // Its signals, or something in it that has signals.
            let has_signals = |name: &str| {
                let member = ty.class().and_then(|c| self.world().member(c, name));
                matches!(member.map(|m| m.kind), Some(MemberKind::Field(f)) if f.ty.class().is_some())
            };
            items.retain(|i| i.kind == Kind::Signal || has_signals(&i.label));
            self.write_when(file, place, &ty, &mut items);
        }
        if can_be_null {
            for item in &mut items {
                item.filter = Some(item.label.clone());
                item.label = format!("?.{}", item.label);
                item.edits.push(Edit { span: dot, text: "?.".into() });
            }
        }
        items
    }

    fn is_when(&self, place: &Place) -> bool {
        let is_path = |t: &&crate::lexer::Token| {
            use crate::lexer::Kind::*;
            matches!(&t.kind, Sign("." | "?." | "%") | NodePath(_) | Quoted(_)) || matches!(&t.kind, Word(w) if w != "when")
        };
        let back = place.tokens.iter().rev().take_while(is_path).count();
        place.word_before(back) == "when"
    }

    /// The value before a dot.
    fn target(&self, file: usize, dot: Span) -> Option<Target> {
        let notes = &self.checked.notes[file];
        let mut found = None;
        each_value(self.source(file), &mut |value| {
            if let ValueKind::Member { target, name, .. } = &value.kind
                && target.span.end <= dot.start
                && dot.end <= name.span.start
                && self.source(file).text[target.span.end as usize..dot.start as usize].trim().is_empty()
            {
                let is = |kind: &ValueKind| std::mem::discriminant(&target.kind) == std::mem::discriminant(kind);
                let (is_base, is_this) = (is(&ValueKind::Base), is(&ValueKind::This));
                let ty = match (&target.kind, notes.uses.get(&target.id)) {
                    // Something that can be null keeps that, even where this line made the checker think otherwise.
                    (_, Some(Use::Local(id))) if !notes.narrowed.contains_key(&target.id) => {
                        notes.locals.get(id).map_or(Type::Unknown, |l| l.ty.clone())
                    }
                    _ => notes.ty(target.id).clone(),
                };
                found = Some(Target { ty, is_base, is_this });
            }
        });
        found.filter(|t| t.is_base || !t.ty.is_unknown())
    }

    fn class_members(&self, class: ClassId, place: &Place, target: &Target, is_type: bool) -> Vec<Item> {
        let mut items = Vec::new();
        if is_type {
            items.extend(self.states(Some(class)).into_iter().map(|i| Item { order: FIRST + 1, ..i }));
        }
        let needs = |m: &Member| {
            if target.is_base {
                matches!(m.kind, MemberKind::Function(_))
            } else if is_type {
                m.is_static
            } else {
                // Through an object, only what each object has.
                !matches!(m.kind, MemberKind::Enum(_) | MemberKind::Constant(_)) || !m.is_static
            }
        };
        items.extend(
            self.members_of(class, place.class).into_iter().filter(|(m, _)| needs(m)).map(|(m, order)| self.member_item(&m, order)),
        );
        if target.is_this
            && let Some(state) = &place.state
        {
            items.extend(self.state_members(class, state));
        }
        items
    }

    /// Every member that can be used from a class, with how close it is: its own first, then what it's built on.
    pub(super) fn members_of(&self, class: ClassId, from: Option<ClassId>) -> Vec<(Member, u8)> {
        let world = self.world();
        let mut out: Vec<(Member, u8)> = Vec::new();
        let mut names = std::collections::HashSet::new();
        let mut classes = self.above(class);
        // An interface belongs to some object.
        classes.extend(world.godot_class("Object").filter(|o| !classes.contains(o)));
        for owner in classes {
            let is_script = world.script(owner).is_some();
            let order = match () {
                _ if owner == class => FIRST,
                _ if is_script => FIRST + 1,
                _ if world.class_name(owner) == "Object" => FIRST + 4,
                _ if world.class_name(owner) == "Node" => FIRST + 3,
                _ => FIRST + 2,
            };
            let members: Vec<Member> = match world.script(owner) {
                Some(script) => script.members.values().cloned().collect(),
                None => world.godot.members(owner).iter().map(|(name, m)| from_godot(name, Some(owner), m)).collect(),
            };
            for member in members {
                let can_use = match member.access {
                    Access::Public => true,
                    Access::Private => from == Some(owner),
                    Access::Protected => from.is_some_and(|f| world.is_built_on(f, owner)),
                };
                // Godot calls those itself.
                let is_callback = matches!(&member.kind, MemberKind::Function(f) if f.callback.is_some());
                if can_use && !(is_callback && !is_script) && !names.contains(&member.name) {
                    names.insert(member.name.clone());
                    out.push((member, order));
                }
            }
        }
        out
    }

    pub(super) fn state_members(&self, class: ClassId, state: &str) -> Vec<Item> {
        let states = self.world().state(class, state);
        states.into_iter().flat_map(|(_, s)| s.members.values()).map(|m| self.member_item(m, FIRST)).collect()
    }

    fn value_members(&self, ty: &Type, is_type: bool) -> Vec<Item> {
        let world = self.world();
        let mut items = Vec::new();
        if matches!(ty, Type::List(_)) && !is_type {
            for name in linq::NAMES {
                let Some((usage, text)) = help::tooltip(name) else { continue };
                items.push(Item { doc: text, ..Item::new(*name, Kind::Function, usage, FIRST) });
            }
        }
        let Some(value) = world.godot.values.get(value_name(world, ty).as_str()) else { return items };
        for (name, member) in &value.members {
            // Ember's own `count` and `any` win.
            if from_godot(name, None, member).is_static == is_type && !items.iter().any(|i| i.label == *name) {
                items.push(self.member_item(&from_godot(name, None, member), FIRST + 1));
            }
        }
        items
    }

    /// `Game.Map.`
    fn in_namespace(&self, file: usize, place: &Place) -> Vec<Item> {
        let world = self.world();
        let is_path = |t: &&crate::lexer::Token| matches!(t.kind, crate::lexer::Kind::Word(_) | crate::lexer::Kind::Sign("."));
        let words: Vec<&crate::lexer::Token> = place.tokens.iter().rev().take_while(is_path).collect();
        let text = &self.source(file).text;
        let is_using = words.iter().any(|t| matches!(t.span.text(text), "using" | "namespace"));
        let mut path: Vec<&str> = words.iter().map(|t| t.span.text(text)).filter(|t| !matches!(*t, "using" | "namespace")).collect();
        path.reverse();
        let path = path.concat();
        let mut items = Vec::new();
        for (id, class) in world.scripts().filter(|(_, c)| c.language == Language::Ember) {
            let Some(rest) = world.namespace(id).and_then(|n| format!("{n}.").strip_prefix(&path).map(|r| r.to_string())) else { continue };
            if rest.is_empty() {
                if !is_using {
                    items.push(Item::new(&class.name, Kind::Class, "class", FIRST));
                }
            } else {
                items.push(Item::new(rest.trim_end_matches('.'), Kind::Namespace, "namespace", FIRST));
            }
        }
        items
    }
}
