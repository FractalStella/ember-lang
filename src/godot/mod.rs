//! What Godot offers: its classes, values, functions and constants, from `data/godot.txt`.

mod load;

use crate::types::{ClassId, EnumId, Type};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::OnceLock;

/// Functions and properties for which "nothing there" is a normal answer.
const NULLABLE: &str = include_str!("../../data/nullable.txt");
const API: &str = include_str!("../../data/godot.txt");

#[derive(Clone, Debug)]
pub struct Parameter {
    pub name: Arc<str>,
    pub ty: Type,
    pub optional: bool,
    /// `None` when that isn't known.
    pub default: Option<LeftOut>,
}

/// What a parameter is when it's left out.
#[derive(Clone, Debug, PartialEq)]
pub enum LeftOut {
    /// The same everywhere, as GDScript.
    Text(Arc<str>),
    /// What this function gives, that the compiler adds to the class.
    Made(ClassId, Arc<str>),
}

#[derive(Clone, Debug, Default)]
pub struct Function {
    pub parameters: Arc<[Parameter]>,
    pub gives: Option<Type>,
    pub is_static: bool,
    /// Godot calls it, like `_process`.
    pub is_callback: bool,
    /// It promises not to change anything.
    pub is_const: bool,
    /// Takes any number of values after its parameters.
    pub is_open: bool,
}

#[derive(Clone, Debug)]
pub enum Member {
    Property { ty: Type, readonly: bool },
    Function(Function),
    Signal(Arc<[Parameter]>),
    Constant(Type),
    Enum(EnumId),
}

pub struct Operation {
    pub sign: &'static str,
    pub right: Option<Type>,
    pub gives: Type,
}

/// One of Godot's values, like Vector3.
pub struct ValueType {
    pub name: &'static str,
    /// What `value[0]` gives.
    pub item: Option<Type>,
    pub members: HashMap<&'static str, Member>,
    pub constructors: Vec<Arc<[Parameter]>>,
    pub operations: Vec<Operation>,
}

pub struct Class {
    pub name: &'static str,
    pub parent: Option<ClassId>,
    pub can_create: bool,
    /// Freed by itself once nobody uses it, so it can't be destroyed while held.
    pub is_counted: bool,
    pub is_editor: bool,
    text: &'static str,
    /// Read the first time somebody asks: most games use a few dozen of the thousand classes.
    members: OnceLock<HashMap<&'static str, Member>>,
}

pub struct Enum {
    pub name: &'static str,
    /// The class it belongs to, or "" when it's global.
    pub owner: &'static str,
    pub values: Vec<(&'static str, i64)>,
    pub is_flags: bool,
}

pub struct Godot {
    pub classes: Vec<Class>,
    pub class_ids: HashMap<&'static str, ClassId>,
    pub values: HashMap<&'static str, ValueType>,
    pub enums: Vec<Enum>,
    enum_ids: HashMap<String, EnumId>,
    /// Functions, constants, enums and enum values usable everywhere.
    pub globals: HashMap<&'static str, Member>,
    /// `Input`, `Engine`...
    pub singletons: HashMap<&'static str, ClassId>,
    nullable: HashSet<&'static str>,
}

impl Godot {
    pub fn class(&self, id: ClassId) -> &Class {
        &self.classes[id.0 as usize]
    }

    /// The members a class adds to its parent.
    pub fn members(&self, id: ClassId) -> &HashMap<&'static str, Member> {
        let class = self.class(id);
        class.members.get_or_init(|| self.read_members(class.name, class.text))
    }

    pub fn lines(&self, id: ClassId) -> impl Iterator<Item = ClassId> + '_ {
        std::iter::successors(Some(id), |id| self.class(*id).parent)
    }

    /// Looks a member up in a class and everything it's built on.
    pub fn member(&self, id: ClassId, name: &str) -> Option<(&Member, ClassId)> {
        self.lines(id).find_map(|c| self.members(c).get(name).map(|m| (m, c)))
    }

    /// A function Godot calls, by the name Ember gives it: `process` for `_process`. Where a normal function already has
    /// that name, only the one with the underscore is the callback.
    pub fn callback(&self, id: ClassId, name: &str) -> Option<(String, &Function)> {
        let engine_name = if name.starts_with('_') { name.to_string() } else { format!("_{name}") };
        let (Member::Function(function), _) = self.member(id, &engine_name)? else { return None };
        let clashes = matches!(self.member(id, engine_name.trim_start_matches('_')), Some((Member::Function(_), _)));
        (function.is_callback && clashes == name.starts_with('_')).then_some((engine_name, function))
    }
}
