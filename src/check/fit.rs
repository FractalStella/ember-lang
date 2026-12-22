//! Whether a value of one type can go where another is expected.

use super::Checker;
use crate::ast::{Value, ValueKind};
use crate::types::{ClassId, Type};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    Yes,
    /// It could be null.
    Null,
    /// It could be anything.
    Anything,
    /// It could be the right one, but Ember can't know.
    Maybe,
    No,
}

/// Godot's lists of one type of value, and what is in them.
fn packed_item(name: &str) -> Option<Type> {
    Some(match name {
        "PackedByteArray" | "PackedInt32Array" | "PackedInt64Array" => Type::Int,
        "PackedFloat32Array" | "PackedFloat64Array" => Type::Float,
        "PackedStringArray" => Type::Text,
        "PackedVector2Array" => Type::Value("Vector2"),
        "PackedVector3Array" => Type::Value("Vector3"),
        "PackedVector4Array" => Type::Value("Vector4"),
        "PackedColorArray" => Type::Value("Color"),
        _ => return None,
    })
}

/// What a list, or something that works like one, holds.
pub fn list_item(ty: &Type) -> Option<Type> {
    match ty {
        Type::List(item) => Some((**item).clone()),
        Type::Value(name) => packed_item(name),
        _ => None,
    }
}

impl Checker<'_, '_> {
    pub(super) fn fit(&self, from: &Type, to: &Type) -> Fit {
        use Type::*;
        match (from, to) {
            _ if from == to => Fit::Yes,
            (Unknown, _) | (_, Unknown) => Fit::Yes,
            (Void | Name(_), _) => Fit::No,
            (_, Variant) => Fit::Yes,
            (Variant, _) => Fit::Anything,
            (Null, Nullable(_)) => Fit::Yes,
            (Null, _) => Fit::Null,
            (Nullable(a), Nullable(b)) => self.fit(a, b),
            (Nullable(a), b) => match self.fit(a, b) {
                Fit::Yes => Fit::Null,
                other => other,
            },
            (a, Nullable(b)) => self.fit(a, b),
            (Int, Float) => Fit::Yes,
            (Enum(e), Int) if self.world.enumeration(*e).is_godot => Fit::Yes,
            (Enum(a), Enum(b)) if a == b => Fit::Yes,
            (Int, Enum(e)) if self.world.enumeration(*e).is_flags => Fit::Yes,
            (Text, Value("StringName" | "NodePath")) | (Value("StringName" | "NodePath"), Text) => Fit::Yes,
            (Value("Vector2i"), Value("Vector2")) | (Value("Vector3i"), Value("Vector3")) | (Value("Rect2i"), Value("Rect2")) => Fit::Yes,
            (Class(a), Class(b)) => self.fit_class(*a, *b),
            (List(a), List(b)) => {
                if **b == Variant || **a == Unknown {
                    Fit::Yes
                } else {
                    Fit::No
                }
            }
            (Value(name), List(item)) if packed_item(name).is_some_and(|i| i == **item || **item == Variant) => Fit::Yes,
            (List(item), Value(name)) if packed_item(name).is_some_and(|i| i == **item || **item == Variant) => Fit::Yes,
            (Dictionary(_), Dictionary(b)) if **b == (Variant, Variant) => Fit::Yes,
            (Function(_), Value("Callable")) => Fit::Yes,
            (Value("Callable"), Function(_)) => Fit::Yes,
            (Signal(_), Value("Signal")) => Fit::Yes,
            (Function(a), Function(b)) => {
                let fewer = a.needed <= b.parameters.len();
                let same = a.parameters.iter().zip(&b.parameters).all(|(a, b)| self.fit(b, a) == Fit::Yes);
                let gives = b.gives == Void || self.fit(&a.gives, &b.gives) == Fit::Yes;
                if fewer && same && gives { Fit::Yes } else { Fit::No }
            }
            _ => Fit::No,
        }
    }

    fn fit_class(&self, a: ClassId, b: ClassId) -> Fit {
        let is_interface = |c| self.world.script(c).is_some_and(|c| c.is_interface);
        if self.world.is_built_on(a, b) {
            Fit::Yes
        } else if self.world.is_built_on(b, a) || is_interface(a) || is_interface(b) || self.world.is_open(a) || self.world.is_open(b) {
            Fit::Maybe
        } else {
            Fit::No
        }
    }

    /// Checks a value that has to become `to`. `what` is the name of the place it goes to, or "".
    pub(super) fn give(&mut self, value: &Value, to: &Type, what: &str) -> Type {
        let from = self.value(value, Some(to));
        self.must_fit(value, &from, to, what);
        from
    }

    pub(super) fn must_fit(&mut self, value: &Value, from: &Type, to: &Type, what: &str) {
        self.note().fits.insert(value.id, to.clone());
        let world = self.world;
        let message = match self.fit(from, to) {
            Fit::Yes if is_bare_type(from) => format!("{} is a type, not a value", self.short_text(value)),
            Fit::Yes => return,
            Fit::Null if *from == Type::Null => {
                format!("{} can't be null: only {} can", if what.is_empty() { "this" } else { what }, world.a(&to.clone().nullable()))
            }
            Fit::Null => format!("{} can be null", self.short_text(value)),
            Fit::Maybe => format!("this may not be {}", world.a(&to.solid())),
            Fit::Anything if what.is_empty() => format!("this must be {}, but {} could be anything", world.a(to), self.short_text(value)),
            Fit::Anything => format!("{what} is {}, but {} could be anything", world.a(to), self.short_text(value)),
            Fit::No if *from == Type::Void => format!("{} gives nothing back", self.short_text(value)),
            Fit::No if matches!(from, Type::Name(_)) => format!("{} is a type, not a value", self.short_text(value)),
            Fit::No if what.is_empty() => format!("this must be {}, not {}", world.a(to), world.a(from)),
            Fit::No => format!("{what} is {}, this is {}", world.a(to), world.a(from)),
        };
        self.error(value.span, message);
    }

    /// A value as written, or "this" when it's long.
    pub(super) fn short_text(&self, value: &Value) -> String {
        const LONGEST: usize = 40;
        let text = self.text(value.inner().span);
        let text = match &value.inner().kind {
            ValueKind::Call { function, .. } => format!("{}()", self.text(function.span)),
            _ => text.to_string(),
        };
        if text.is_empty() || text.len() > LONGEST || text.contains('\n') { "this".into() } else { text }
    }

    /// The type that both values fit, for `a ? b : c` and lists.
    pub(super) fn shared(&self, a: &Type, b: &Type) -> Option<Type> {
        let nullable = a.is_nullable() || b.is_nullable();
        let finish = |t: Type| if nullable { t.nullable() } else { t };
        match (a, b) {
            (Type::Null, _) => return Some(b.clone().nullable()),
            (_, Type::Null) => return Some(a.clone().nullable()),
            _ => {}
        }
        let (a, b) = (a.solid(), b.solid());
        if self.fit(&a, &b) == Fit::Yes {
            return Some(finish(b));
        }
        if self.fit(&b, &a) == Fit::Yes {
            return Some(finish(a));
        }
        let (a, b) = (a.class()?, b.class()?);
        let parent = self.world.line(a).find(|c| self.world.is_built_on(b, *c))?;
        Some(finish(Type::Class(parent)))
    }
}

/// Classes and enums can be passed on, as in GDScript. `int` and `Vector2` can't.
pub(super) fn is_bare_type(ty: &Type) -> bool {
    matches!(ty, Type::Name(inner) if !matches!(**inner, Type::Class(_) | Type::Enum(_)))
}
