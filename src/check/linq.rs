//! Ember's functions on lists.

use super::Checker;
use super::Limit;
use super::fit::list_item;
use crate::ast::*;
use crate::types::{Signature, Type};
use std::sync::Arc;

pub const NAMES: &[&str] = &[
    "where",
    "select",
    "order_by",
    "order_by_descending",
    "first",
    "first_or_null",
    "any",
    "all",
    "count",
    "sum",
    "min_by",
    "max_by",
    "take",
    "skip",
    "distinct",
    "group_by",
    "to_dictionary",
    "of_type",
];

/// The function of Godot's lists that does the same.
pub fn godot_function(name: &str) -> Option<&'static str> {
    Some(match name {
        "where" => "filter",
        "select" => "map",
        "order_by" | "order_by_descending" => "sort_custom",
        "any" => "any",
        "all" => "all",
        "count" => "size",
        "sum" => "reduce",
        "take" | "skip" => "slice",
        _ => return None,
    })
}

impl Checker<'_, '_> {
    pub(super) fn linq(&mut self, value: &Value, target: &Value, name: &str, arguments: &[Argument]) -> Type {
        let list = self.note().ty(target.id).solid();
        let item = list_item(&list).unwrap_or(Type::Unknown);
        let same = Type::list(item.clone());
        // `count(sword)` is Godot's own: how many are equal to it.
        let given = arguments.first().map(|a| &a.value);
        let is_function = given.is_some_and(|g| matches!(g.kind, ValueKind::Lambda { .. }));
        if name == "count" && given.is_some() && !is_function {
            self.give(&arguments[0].value, &item, "");
            return Type::Int;
        }
        let needs_one = !matches!(name, "first" | "first_or_null" | "any" | "count" | "sum" | "distinct");
        let at_most = usize::from(name != "distinct");
        if arguments.len() > at_most || (needs_one && arguments.is_empty()) {
            let example = match name {
                "take" | "skip" => format!("{name}(3)"),
                "of_type" => "of_type(Enemy)".into(),
                "distinct" => "distinct()".into(),
                _ => format!("{name}(e => ...)"),
            };
            self.error(value.span, format!("{name} is used like this: {example}"));
            arguments.iter().for_each(|a| _ = self.value(&a.value, None));
            return Type::Unknown;
        }
        let Some(given) = given else {
            return match name {
                "first" => item,
                "first_or_null" => item.nullable(),
                "any" => Type::Bool,
                "count" => Type::Int,
                "sum" => self.total(value, &item),
                _ => same,
            };
        };
        if name == "of_type" {
            let Type::Name(ty) = self.value(given, None) else {
                self.error(given.span, "of_type needs a class, like of_type(Enemy)");
                return Type::Unknown;
            };
            return Type::list((*ty).clone());
        }
        if matches!(name, "take" | "skip") {
            self.give(given, &Type::Int, name);
            return same;
        }
        let test = matches!(name, "where" | "first" | "first_or_null" | "any" | "all" | "count");
        let gives = if test { Type::Bool } else { Type::Unknown };
        let wanted = Type::Function(Arc::new(Signature { parameters: vec![item.clone()], needed: 1, gives }));
        let before = std::mem::replace(&mut self.function.limit, Limit::Linq);
        let found = self.give(given, &wanted, "");
        self.function.limit = before;
        let result = match found {
            Type::Function(signature) => signature.gives.clone(),
            _ => Type::Unknown,
        };
        if result == Type::Void {
            self.error(given.span, format!("the function in {name} must give a value"));
        }
        match name {
            "select" => Type::list(result),
            "first" => item,
            "first_or_null" | "min_by" | "max_by" => item.nullable(),
            "any" | "all" => Type::Bool,
            "count" => Type::Int,
            "sum" => self.total(given, &result),
            "group_by" => Type::dictionary(result, same),
            "to_dictionary" => Type::dictionary(result, item),
            _ => same,
        }
    }

    fn total(&mut self, value: &Value, ty: &Type) -> Type {
        if self.result(Operator::Add, ty, ty).is_none() && !ty.is_unknown() {
            self.error(value.span, format!("sum doesn't work on {}", self.world.a(ty)));
            return Type::Unknown;
        }
        ty.clone()
    }
}
