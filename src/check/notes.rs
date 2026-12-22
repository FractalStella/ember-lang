//! What the checker found out about each value and variable. The code maker and the editor read it from here.

use super::world::Member;
use crate::ast::Id;
use crate::types::Type;
use std::collections::{HashMap, HashSet};

/// What a name, or a `.name`, turned out to be.
#[derive(Clone, Debug)]
pub enum Use {
    Local(Id),
    /// A member of a class. `state` when it belongs to one of its states.
    Member {
        member: Box<Member>,
        state: Option<String>,
    },
    /// A member of a list, a text, a vector...
    ValueMember,
    /// `Chase` in `state == Chase`
    State(String),
    /// `state` itself
    CurrentState,
    Type(Type),
    Autoload(String),
    Singleton(String),
    /// One of Godot's global functions or constants
    Global(String),
    /// A function Ember adds: `find`, `where`, `next_frame`...
    Special(&'static str),
}

#[derive(Clone, Debug)]
pub struct Local {
    pub name: String,
    pub ty: Type,
    /// Used by a small function or a delayed line, and given another value somewhere: both must see the same one.
    pub is_shared: bool,
}

#[derive(Default)]
pub struct Notes {
    pub types: Vec<Type>,
    /// The type a value has to become where it's used, by the value's id.
    pub fits: HashMap<Id, Type>,
    pub uses: HashMap<Id, Use>,
    pub locals: HashMap<Id, Local>,
    /// For each call: which argument fills each parameter. `None` leaves its default.
    pub arguments: HashMap<Id, Vec<Option<usize>>>,
    /// Functions given to a signal that sends more than they take: how many to drop.
    pub dropped: HashMap<Id, usize>,
    /// Values that a check told more about: the type they were declared with.
    pub narrowed: HashMap<Id, Type>,
    /// Fields that are filled just before `ready()`.
    pub ready: HashSet<Id>,
    /// Parameters whose default value is the same for every object.
    pub constants: HashSet<Id>,
    /// What the signal of each `when` sends.
    pub signals: HashMap<Id, Vec<Type>>,
}

impl Notes {
    pub fn new(ids: Id) -> Notes {
        Notes { types: vec![Type::Unknown; ids as usize], ..Notes::default() }
    }

    pub fn ty(&self, id: Id) -> &Type {
        self.types.get(id as usize).unwrap_or(&Type::Unknown)
    }
}
