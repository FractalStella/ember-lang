//! Every class, enum and autoload of the project together with Godot's, and what is in them.

use super::Problems;
use crate::ast::{self, Access, MemberKind as Written, Small};
use crate::godot::{self, Godot, Parameter};
use crate::project::Project;
use crate::source::{Problem, Span};
use crate::types::{ClassId, EnumId, Type};
use std::collections::HashMap;
use std::sync::Arc;

mod gather;

/// The classes Ember's own runtime offers, like the answer of `cast_ray`.
const RUNTIME: &str = include_str!("../../runtime/ember.gd");
const RUNTIME_CLASSES: [&str; 2] = ["RayHit2D", "RayHit3D"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Ember,
    GDScript,
    CSharp,
    /// Part of Ember's runtime
    Runtime,
}

pub struct Class {
    pub name: String,
    /// The script it is in.
    pub path: String,
    pub language: Language,
    /// For Ember: which file, and which of its small classes. `None` is the main one.
    pub file: usize,
    pub small: Option<usize>,
    /// For a class inside a GDScript class.
    pub outer: Option<ClassId>,
    pub is_interface: bool,
    pub is_abstract: bool,
    pub is_private: bool,
    pub parent: Option<ClassId>,
    pub interfaces: Vec<ClassId>,
    pub members: HashMap<String, Member>,
    pub states: Vec<State>,
    /// `None` when it has no constructor of its own.
    pub constructor: Option<Arc<[Parameter]>>,
}

pub struct State {
    pub name: String,
    pub is_override: bool,
    pub members: HashMap<String, Member>,
}

pub struct Enum {
    pub name: String,
    pub owner: Option<ClassId>,
    /// The file of an enum outside any class.
    pub path: String,
    pub values: Vec<String>,
    pub is_flags: bool,
    /// Godot's own mix with whole numbers.
    pub is_godot: bool,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    /// The class that has it. `None` for what is global.
    pub owner: Option<ClassId>,
    pub kind: MemberKind,
    pub access: Access,
    pub is_static: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum MemberKind {
    Field(Field),
    Function(Arc<Function>),
    Signal(Arc<[Parameter]>),
    Constant(Type),
    Enum(EnumId),
}

#[derive(Clone, Debug)]
pub struct Field {
    pub ty: Type,
    pub is_readonly: bool,
    pub is_late: bool,
    pub is_export: bool,
    /// Has a `set` block
    pub has_setter: bool,
    pub is_godot: bool,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub parameters: Arc<[Parameter]>,
    /// `Void` when it gives nothing.
    pub gives: Type,
    /// It has an `await` in it.
    pub waits: bool,
    pub is_abstract: bool,
    pub is_open: bool,
    /// It promises not to change anything.
    pub is_const: bool,
    /// The name Godot calls it by, like `_process`.
    pub callback: Option<String>,
    /// Only states have it, not the class itself.
    pub only_in_states: bool,
}

impl Function {
    pub fn empty() -> Function {
        Function {
            parameters: Arc::new([]),
            gives: Type::Void,
            waits: false,
            is_abstract: false,
            is_open: false,
            is_const: false,
            callback: None,
            only_in_states: false,
        }
    }
}

pub struct World<'p> {
    pub project: &'p Project,
    pub godot: &'p Godot,
    /// Their ids follow on Godot's.
    classes: Vec<Class>,
    enums: Vec<Enum>,
    /// Classes known by name everywhere.
    names: HashMap<String, ClassId>,
    /// Enums that belong to no class.
    pub enum_names: HashMap<String, EnumId>,
    /// `private class`: only for its own file.
    private: HashMap<(usize, String), ClassId>,
    /// The type of the object each autoload is.
    pub autoloads: HashMap<String, Type>,
    /// The main class of each script.
    pub by_path: HashMap<String, ClassId>,
    /// The names GDScript gives to scripts it loads, by the class they stand in.
    loaded: HashMap<(ClassId, String), ClassId>,
}

/// Where a name is used: decides which names can be seen.
#[derive(Clone, Copy)]
pub struct Place {
    pub file: usize,
    pub class: Option<ClassId>,
}

impl<'p> World<'p> {
    /// `None` for Godot's own classes.
    pub fn script(&self, id: ClassId) -> Option<&Class> {
        self.classes.get(id.0.checked_sub(self.first_id())? as usize)
    }

    pub fn scripts(&self) -> impl Iterator<Item = (ClassId, &Class)> {
        self.classes.iter().enumerate().map(|(i, c)| (ClassId(self.first_id() + i as u32), c))
    }

    pub fn enumeration(&self, id: EnumId) -> &Enum {
        &self.enums[id.0 as usize]
    }

    pub fn class_name(&self, id: ClassId) -> &str {
        self.script(id).map_or_else(|| self.godot.class(id).name, |c| &c.name)
    }

    /// The class as written, for Ember's own.
    pub fn written(&self, id: ClassId) -> Option<&'p ast::Class> {
        let class = self.script(id).filter(|c| c.language == Language::Ember)?;
        let file = &self.project.sources[class.file].parsed.file;
        match class.small {
            None => file.main.as_ref(),
            Some(i) => match &file.small[i] {
                Small::Class(class) => Some(class),
                Small::Enum(_) => None,
            },
        }
    }

    /// The members a class writes itself, or those of one of its states.
    pub fn written_members(&self, id: ClassId, state: Option<&str>) -> Vec<&'p ast::Member> {
        let Some(written) = self.written(id) else { return Vec::new() };
        let Some(state) = state else { return written.members.iter().collect() };
        let states = written.members.iter().filter_map(|m| match &m.kind {
            Written::State(s) if s.name.text == state => Some(&s.members),
            _ => None,
        });
        states.flatten().collect()
    }

    // What the rest of the compiler asks

    pub fn class_named(&self, name: &str, file: usize) -> Option<ClassId> {
        let private = self.private.get(&(file, name.to_string()));
        private.or_else(|| self.names.get(name)).or_else(|| self.godot.class_ids.get(name)).copied()
    }

    /// Every name a class can be asked for by, for suggestions.
    pub fn class_names(&self) -> impl Iterator<Item = &str> {
        self.names.keys().map(|n| n.as_str()).chain(self.godot.class_ids.keys().copied())
    }

    pub fn godot_class(&self, name: &str) -> Option<ClassId> {
        self.godot.class_ids.get(name).copied()
    }

    pub fn parent(&self, id: ClassId) -> Option<ClassId> {
        self.script(id).map_or_else(|| self.godot.class(id).parent, |c| c.parent)
    }

    /// The class itself, its parent, the parent of that...
    pub fn line(&self, id: ClassId) -> impl Iterator<Item = ClassId> + '_ {
        // A circle can't be made on purpose, but half-linked classes are asked too.
        std::iter::successors(Some(id), |id| self.parent(*id)).take(self.classes.len() + 64)
    }

    /// The first of Godot's own classes a class is built on.
    pub fn parent_godot_class(&self, id: ClassId) -> Option<ClassId> {
        self.line(id).find(|c| self.script(*c).is_none())
    }

    /// Whether an interface of this class, or of one it is built on, asks for a member with this name.
    pub fn is_from_interface(&self, id: ClassId, name: &str) -> bool {
        let mut interfaces: Vec<ClassId> = self.line(id).filter_map(|c| self.script(c)).flat_map(|c| c.interfaces.clone()).collect();
        while let Some(interface) = interfaces.pop() {
            let Some(promise) = self.script(interface) else { continue };
            if promise.members.contains_key(name) {
                return true;
            }
            interfaces.extend(&promise.interfaces);
        }
        false
    }

    /// Whether `id` is `base`, or built on it, or has promised it.
    pub fn is_built_on(&self, id: ClassId, base: ClassId) -> bool {
        self.line(id)
            .any(|c| c == base || self.script(c).is_some_and(|c| c.interfaces.iter().any(|i| *i != id && self.is_built_on(*i, base))))
    }

    pub fn is_godot_kind(&self, id: ClassId, name: &str) -> bool {
        self.godot_class(name).is_some_and(|base| self.is_built_on(id, base))
    }

    /// Whether an object can be destroyed while somebody still holds it.
    pub fn can_be_destroyed(&self, id: ClassId) -> bool {
        self.script(id).is_some_and(|c| c.is_interface) || !self.is_godot_kind(id, "RefCounted")
    }

    /// Classes from C#, or built on something that couldn't be found: any member could be there.
    pub fn is_open(&self, id: ClassId) -> bool {
        self.line(id).any(|c| self.script(c).is_some_and(|c| c.language == Language::CSharp))
    }

    pub fn member(&self, id: ClassId, name: &str) -> Option<Member> {
        for class in self.line(id) {
            let Some(script) = self.script(class) else {
                let (member, owner) = self.godot.member(class, name)?;
                return Some(from_godot(name, Some(owner), member));
            };
            if let Some(member) = script.members.get(name) {
                return Some(member.clone());
            }
            if let Some(member) = script.interfaces.iter().find_map(|i| self.member(*i, name)) {
                return Some(member);
            }
        }
        if self.script(id).is_some_and(|c| c.is_interface) {
            return self.member(self.godot_class("Object")?, name);
        }
        None
    }

    /// The names of all members of a class, for suggestions.
    pub fn member_names(&self, id: ClassId) -> Vec<String> {
        let mut out = Vec::new();
        for class in self.line(id) {
            match self.script(class) {
                Some(script) => out.extend(script.members.keys().cloned()),
                None => out.extend(self.godot.members(class).keys().map(|k| k.to_string())),
            }
        }
        out
    }

    /// The classes, from the child up, that write something in this state.
    pub fn state(&self, id: ClassId, name: &str) -> Vec<(ClassId, &State)> {
        let found = self.line(id).filter_map(|c| self.script(c).and_then(|s| s.states.iter().find(|s| s.name == name)).map(|s| (c, s)));
        found.collect()
    }

    /// Every state a class has, its parents' first.
    pub fn state_names(&self, id: ClassId) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        let line: Vec<ClassId> = self.line(id).collect();
        for state in line.iter().rev().filter_map(|c| self.script(*c)).flat_map(|c| &c.states) {
            if !out.contains(&state.name.as_str()) {
                out.push(&state.name);
            }
        }
        out
    }

    /// The class of the root of a scene.
    pub fn scene_class(&self, path: &str) -> Option<ClassId> {
        self.node_class(path, "")
    }

    /// The class of a node in a scene, looking into the scenes inside it.
    pub fn node_class(&self, scene: &str, node: &str) -> Option<ClassId> {
        let nodes = &self.project.scenes.get(scene)?.nodes;
        if let Some(found) = nodes.iter().find(|n| n.path == node) {
            let script = found.script.as_ref().and_then(|s| self.by_path.get(s)).copied();
            let class = || self.godot_class(found.class.as_deref()?);
            return script.or_else(|| self.node_class(found.scene.as_deref().filter(|s| *s != scene)?, "")).or_else(class);
        }
        // Inside a scene that this one has a copy of, or that it is built on.
        nodes.iter().find_map(|n| {
            let inner = n.scene.as_deref().filter(|s| *s != scene)?;
            let rest = if n.path.is_empty() { node } else { node.strip_prefix(&n.path)?.strip_prefix('/')? };
            self.node_class(inner, rest)
        })
    }

    /// Whether everything in a scene could be read. Imported models (`.glb`) and binary scenes can't.
    pub fn knows_scene(&self, scene: &str) -> bool {
        self.project
            .scenes
            .get(scene)
            .is_some_and(|s| s.nodes.iter().all(|n| n.scene.as_deref().is_none_or(|i| i != scene && self.knows_scene(i))))
    }

    /// The scenes, and the place in them, where a class or one built on it is used.
    pub fn scenes_with(&self, class: ClassId) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (path, scene) in &self.project.scenes {
            for node in &scene.nodes {
                let script = node.script.as_ref().and_then(|s| self.by_path.get(s));
                if script.is_some_and(|c| self.is_built_on(*c, class)) {
                    out.push((path.clone(), node.path.clone()));
                }
            }
        }
        out
    }

    /// The path of the node that `%name` finds.
    pub fn unique_node(&self, scene: &str, name: &str) -> Option<String> {
        // A scene built on another one only lists what it changes.
        let scenes = &self.project.scenes;
        let base = |scene: &&str| scenes.get(*scene)?.nodes.iter().find(|n| n.path.is_empty())?.scene.as_deref();
        let line = std::iter::successors(Some(scene), base).take(scenes.len());
        let mut nodes = line.filter_map(|scene| scenes.get(scene)).flat_map(|scene| &scene.nodes);
        nodes.find(|n| n.is_unique && n.name == name).map(|n| n.path.clone())
    }

    // Types

    /// Works out a written type. Says what is wrong with it, once.
    pub fn resolve(&self, ty: &ast::TypeRef, place: Place, problems: &mut Problems) -> Type {
        match &ty.kind {
            ast::TypeKind::Missing => Type::Unknown,
            ast::TypeKind::List(item) => Type::list(self.resolve(item, place, problems)),
            ast::TypeKind::Nullable(inner) => self.resolve(inner, place, problems).nullable(),
            ast::TypeKind::Path(path, arguments) => {
                let given: Vec<Type> = arguments.iter().map(|a| self.resolve(a, place, problems)).collect();
                self.resolve_path(path, given, ty.span, place).unwrap_or_else(|message| {
                    if !message.is_empty() {
                        problems.add(place.file, Problem::error(ty.span, message));
                    }
                    Type::Unknown
                })
            }
        }
    }

    fn resolve_path(&self, path: &[ast::Name], given: Vec<Type>, span: Span, place: Place) -> Result<Type, String> {
        let name = path[0].text.as_str();
        if path.len() == 1 {
            let count = given.len();
            let function = |gives, parameters: &[Type]| {
                let signature = crate::types::Signature { parameters: parameters.to_vec(), needed: parameters.len(), gives };
                Ok(Type::Function(Arc::new(signature)))
            };
            match (name, given.as_slice()) {
                ("Dictionary", [key, value]) => return Ok(Type::dictionary(key.clone(), value.clone())),
                ("Dictionary", [_, ..]) => return Err("a Dictionary needs two types: Dictionary<string, int>".into()),
                ("Action", parameters) => return function(Type::Void, parameters),
                ("Func", [parameters @ .., gives]) => return function(gives.clone(), parameters),
                ("Func", []) => return Err("write what it gives back: Func<int>".into()),
                ("List" | "Array", [_]) => {
                    return Err(format!(
                        "write {}[]",
                        span.text(&self.project.sources[place.file].text).trim_end_matches('>').split('<').nth(1).unwrap_or("")
                    ));
                }
                _ if count > 0 => return Err(format!("{name} takes no types")),
                _ => {}
            }
        }
        let wrong_habit = match name {
            "String" => Some("string"),
            "Array" => Some("Variant[]"),
            "double" => Some("float"),
            "var" => Some("the type"),
            "func" | "def" | "function" => Some("void name() { }"),
            "GameObject" => Some("Node3D"),
            _ => None,
        };
        if let Some(right) = wrong_habit.filter(|_| path.len() == 1 && self.class_named(name, place.file).is_none()) {
            return Err(format!("write {right}"));
        }
        // The longest front that is a class: `Zombie.Kind`, or `Game.Map.Door` with its namespace.
        if let Some(ty) = self.type_named(name, place) {
            return path[1..].iter().try_fold(ty, |ty, part| match ty {
                Type::Class(class) => match self.member(class, &part.text) {
                    Some(Member { kind: MemberKind::Enum(e), .. }) => Ok(Type::Enum(e)),
                    _ => Err(format!("{} has no type \"{}\"", self.class_name(class), part.text)),
                },
                _ => Err(format!("{name} has no type \"{}\"", part.text)),
            });
        }
        let last = &path[path.len() - 1].text;
        if path.len() > 1
            && let Some(class) = self.class_named(last, place.file)
        {
            let namespace: Vec<&str> = path[..path.len() - 1].iter().map(|n| n.text.as_str()).collect();
            if self.namespace(class) == Some(namespace.join(".").as_str()) {
                return Ok(Type::Class(class));
            }
        }
        if name.is_empty() {
            return Err(String::new());
        }
        let known = self.class_names().chain(self.enum_names.keys().map(|k| k.as_str())).chain(self.godot.values.keys().copied());
        let hint = crate::source::closest(name, known).map(|k| format!(", did you mean {k}?")).unwrap_or_default();
        Err(format!("there is no type \"{name}\"{hint}"))
    }

    /// A type by one name, as seen from a place.
    pub fn type_named(&self, name: &str, place: Place) -> Option<Type> {
        let using = self
            .project
            .sources
            .get(place.file)
            .and_then(|s| s.parsed.file.usings.iter().find(|u| u.name.text == name && u.file.is_some()));
        if let Some(file) = using.and_then(|u| u.file.as_ref()) {
            return Some(self.by_path.get(&file.text).map_or(Type::Unknown, |c| Type::Class(*c)));
        }
        if let Some(Member { kind: MemberKind::Enum(e), .. }) = place.class.and_then(|c| self.member(c, name)) {
            return Some(Type::Enum(e));
        }
        // Enums of the main class can be used by the small ones below it.
        let main = self.project.sources.get(place.file).and_then(|s| self.by_path.get(&s.path));
        if let Some(Member { kind: MemberKind::Enum(e), .. }) = main.and_then(|c| self.script(*c)).and_then(|c| c.members.get(name)) {
            return Some(Type::Enum(*e));
        }
        if let Some(class) = self.class_named(name, place.file) {
            return Some(Type::Class(class));
        }
        if let Some(e) = self.enum_names.get(name) {
            return Some(Type::Enum(*e));
        }
        if name == "String" || name == "Array" || name == "void" {
            return None;
        }
        self.builtin(name)
    }

    pub fn namespace(&self, id: ClassId) -> Option<&str> {
        let class = self.script(id).filter(|c| c.language == Language::Ember)?;
        self.project.sources[class.file].parsed.file.namespace.as_ref().map(|n| n.text.as_str())
    }

    /// The namespace a file has to write a `using` for, to use this class.
    pub fn needed_using(&self, class: ClassId, file: usize) -> Option<&str> {
        let needed = self.namespace(class)?;
        let file = &self.project.sources[file].parsed.file;
        let own = file.namespace.as_ref().map_or("", |n| n.text.as_str());
        let inside = own == needed || own.strip_prefix(needed).is_some_and(|rest| rest.starts_with('.'));
        (!inside && !file.usings.iter().any(|u| u.name.text == needed)).then_some(needed)
    }

    /// The type as Ember writes it.
    pub fn type_name(&self, ty: &Type) -> String {
        match ty {
            Type::Unknown => "something unknown".into(),
            Type::Void => "nothing".into(),
            Type::Null => "null".into(),
            Type::Bool => "bool".into(),
            Type::Int => "int".into(),
            Type::Float => "float".into(),
            Type::Text => "string".into(),
            Type::Variant => "Variant".into(),
            Type::Value(name) => (*name).into(),
            Type::Enum(id) => {
                let e = self.enumeration(*id);
                e.owner.map_or(e.name.clone(), |o| format!("{}.{}", self.class_name(o), e.name))
            }
            Type::Class(id) => self.class_name(*id).into(),
            Type::List(item) => format!("{}[]", self.type_name(item)),
            Type::Dictionary(pair) if **pair == (Type::Variant, Type::Variant) => "Dictionary".into(),
            Type::Dictionary(pair) => format!("Dictionary<{}, {}>", self.type_name(&pair.0), self.type_name(&pair.1)),
            Type::Function(signature) => {
                let mut types: Vec<String> = signature.parameters.iter().map(|p| self.type_name(p)).collect();
                let name = if signature.gives == Type::Void { "Action" } else { "Func" };
                if signature.gives != Type::Void {
                    types.push(self.type_name(&signature.gives));
                }
                if types.is_empty() { name.into() } else { format!("{name}<{}>", types.join(", ")) }
            }
            Type::Signal(_) => "signal".into(),
            Type::Nullable(inner) => format!("{}?", self.type_name(inner)),
            Type::Name(inner) => format!("type {}", self.type_name(inner)),
        }
    }

    /// "an int", "a string"
    pub fn a(&self, ty: &Type) -> String {
        let name = self.type_name(ty);
        match ty {
            Type::Unknown | Type::Void | Type::Null => name,
            Type::Name(_) => format!("a {name}"),
            _ if name.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']) => format!("an {name}"),
            _ => format!("a {name}"),
        }
    }
}

/// The path of a node counted from the root, or `None` above it.
pub fn resolve_path(from: &str, path: &str) -> Option<String> {
    let mut parts: Vec<&str> = from.split('/').filter(|p| !p.is_empty()).collect();
    for part in path.split('/') {
        match part {
            ".." => _ = parts.pop()?,
            "." => {}
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

pub fn from_godot(name: &str, owner: Option<ClassId>, member: &godot::Member) -> Member {
    let mut is_static = false;
    let kind = match member {
        godot::Member::Property { ty, readonly } => MemberKind::Field(Field {
            ty: ty.clone(),
            is_readonly: *readonly,
            is_late: false,
            is_export: false,
            has_setter: false,
            is_godot: true,
        }),
        godot::Member::Function(f) => {
            is_static = f.is_static;
            MemberKind::Function(Arc::new(Function {
                parameters: f.parameters.clone(),
                gives: f.gives.clone().unwrap_or(Type::Void),
                waits: false,
                is_abstract: false,
                is_open: f.is_open,
                is_const: f.is_const,
                callback: f.is_callback.then(|| name.to_string()),
                only_in_states: false,
            }))
        }
        godot::Member::Signal(parameters) => MemberKind::Signal(parameters.clone()),
        godot::Member::Constant(ty) => {
            is_static = true;
            MemberKind::Constant(ty.clone())
        }
        godot::Member::Enum(id) => {
            is_static = true;
            MemberKind::Enum(*id)
        }
    };
    gather::godot_member(name, owner, kind, is_static)
}
