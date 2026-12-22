//! What a value can be.

use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClassId(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EnumId(pub u32);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Type {
    /// Something is wrong with it already, so nothing more is said about it.
    Unknown,
    Void,
    Null,
    Bool,
    Int,
    Float,
    Text,
    Variant,
    /// Godot's values: Vector3, Color, StringName, Callable...
    Value(&'static str),
    Enum(EnumId),
    Class(ClassId),
    List(Rc<Type>),
    Dictionary(Rc<(Type, Type)>),
    Function(Rc<Signature>),
    Signal(Rc<Vec<Type>>),
    Nullable(Rc<Type>),
    /// The name of a type, used as a value: `find(Car)`
    Name(Rc<Type>),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Signature {
    pub parameters: Vec<Type>,
    /// How many parameters must be given.
    pub needed: usize,
    pub gives: Type,
}

impl Type {
    pub fn list(item: Type) -> Type {
        Type::List(Rc::new(item))
    }

    pub fn dictionary(key: Type, value: Type) -> Type {
        Type::Dictionary(Rc::new((key, value)))
    }

    pub fn nullable(self) -> Type {
        match self {
            Type::Nullable(_) | Type::Variant | Type::Null | Type::Unknown => self,
            _ => Type::Nullable(Rc::new(self)),
        }
    }

    /// Without the `?`
    pub fn solid(&self) -> Type {
        match self {
            Type::Nullable(inner) => (**inner).clone(),
            _ => self.clone(),
        }
    }

    pub fn is_nullable(&self) -> bool {
        matches!(self, Type::Nullable(_) | Type::Null | Type::Variant)
    }

    pub fn is_unknown(&self) -> bool {
        *self == Type::Unknown
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Type::Int | Type::Float)
    }

    pub fn class(&self) -> Option<ClassId> {
        match self {
            Type::Class(id) => Some(*id),
            Type::Nullable(inner) => inner.class(),
            _ => None,
        }
    }
}
