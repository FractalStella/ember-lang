//! Conditions, maths and comparisons.

use super::fit::{Fit, list_item};
use super::flow::Flow;
use super::{Checker, flow};
use crate::ast::*;
use crate::source::Span;
use crate::types::Type;

impl Checker<'_, '_> {
    /// A value that must be true or false. Gives what is known when it's true, and when it's false.
    pub(super) fn condition(&mut self, value: &Value) -> (Flow, Flow) {
        let (yes, no) = self.condition_kind(value);
        let ty = self.note().ty(value.id).clone();
        if !matches!(ty, Type::Bool | Type::Unknown) {
            let message = match ty {
                Type::Void => format!("a condition must be true or false, {} gives nothing back", self.short_text(value)),
                _ => format!("a condition must be true or false, {} is {}", self.short_text(value), self.world.a(&ty)),
            };
            self.error(value.span, message);
        }
        (yes, no)
    }

    pub(super) fn condition_kind(&mut self, value: &Value) -> (Flow, Flow) {
        let result = match &value.kind {
            ValueKind::Group(inner) => self.condition_kind(inner),
            ValueKind::Prefix { operator: Operator::Not, value: inner } => {
                let (yes, no) = self.condition(inner);
                (no, yes)
            }
            ValueKind::Binary { operator: Operator::And, left, right } => {
                let (left_yes, left_no) = self.condition(left);
                self.flow = left_yes;
                let (yes, right_no) = self.condition(right);
                (yes, left_no.join(right_no))
            }
            ValueKind::Binary { operator: Operator::Or, left, right } => {
                let (left_yes, left_no) = self.condition(left);
                self.flow = left_no;
                let (right_yes, no) = self.condition(right);
                (left_yes.join(right_yes), no)
            }
            ValueKind::Binary { operator: operator @ (Operator::Equal | Operator::NotEqual), left, right } => {
                self.equality(*operator == Operator::Equal, left, right)
            }
            ValueKind::Is { value: inner, not, ty } => {
                let from = self.value(inner, None);
                let to = self.resolve(ty);
                self.check_can_be(inner, &from, &to, ty.span);
                let (mut yes, no) = (self.flow.clone(), self.flow.clone());
                // A check never makes a type less exact: `boss is Enemy` keeps the Boss.
                let is_already = self.fit(&from.solid(), &to) == Fit::Yes && !matches!(from, Type::Variant | Type::Unknown);
                if is_already && !from.is_nullable() {
                    self.warn(inner.span, "always_true", format!("{} already is {}", self.short_text(inner), self.world.a(&to)));
                }
                let better = if is_already { from.solid() } else { to };
                self.learn(&mut yes, inner, better);
                if *not { (no, yes) } else { (yes, no) }
            }
            _ => {
                self.value(value, Some(&Type::Bool));
                return (self.flow.clone(), self.flow.clone());
            }
        };
        self.note().types[value.id as usize] = Type::Bool;
        if let Some(inner) = same_inside(value) {
            let ty = self.note().ty(inner.id).clone();
            self.note().types[value.id as usize] = ty;
        }
        result
    }

    fn equality(&mut self, equal: bool, left: &Value, right: &Value) -> (Flow, Flow) {
        let a = self.value(left, None);
        let b = self.value(right, Some(&a));
        self.check_comparable(right.span, &a, &b);
        let (yes, mut no) = (self.flow.clone(), self.flow.clone());
        let (checked, ty) = if b == Type::Null { (left, &a) } else { (right, &b) };
        if a == Type::Null || b == Type::Null {
            let can_be_gone = ty.class().is_some_and(|c| self.world.can_be_destroyed(c));
            if ty.is_nullable() {
                if *ty != Type::Null && *ty != Type::Variant {
                    let solid = ty.solid();
                    self.learn(&mut no, checked, solid);
                }
            } else if !can_be_gone && !ty.is_unknown() && !self.may_be_empty(checked) {
                self.warn(checked.span, "always_true", format!("{} is never null", self.short_text(checked)));
            }
        } else if a.is_nullable() != b.is_nullable() && a != Type::Variant && b != Type::Variant {
            // Equal to something that is never null.
            let (value, ty) = if a.is_nullable() { (left, a.solid()) } else { (right, b.solid()) };
            let mut same = self.flow.clone();
            self.learn(&mut same, value, ty);
            return if equal { (same, no) } else { (no, same) };
        }
        if equal { (yes, no) } else { (no, yes) }
    }

    pub(super) fn check_comparable(&mut self, span: Span, a: &Type, b: &Type) {
        let (a, b) = (a.solid(), b.solid());
        if a == Type::Null || b == Type::Null {
            return;
        }
        let fits = |a: &Type, b: &Type| !matches!(self.fit(a, b), Fit::No);
        if !fits(&a, &b) && !fits(&b, &a) {
            self.error(span, format!("{} can't be compared with {}", self.world.a(&a), self.world.a(&b)));
        }
    }

    pub(super) fn prefix(&mut self, operator: Operator, inner: &Value) -> Type {
        let ty = self.value(inner, None);
        self.need_solid(inner, &ty);
        match (&ty, operator) {
            (Type::Unknown, _) => Type::Unknown,
            (Type::Int, _) => Type::Int,
            (Type::Float, Operator::Negative) => Type::Float,
            (Type::Enum(_), Operator::BitNot) => ty,
            (Type::Value(name), Operator::Negative)
                if self.world.godot.values.get(name).is_some_and(|v| v.operations.iter().any(|o| o.sign == "unary-")) =>
            {
                ty
            }
            _ => {
                self.error(inner.span, format!("{} doesn't work on {}", operator.text(), self.world.a(&ty)));
                Type::Unknown
            }
        }
    }

    /// Says so when a value of a calculation can be null or anything. The type without the `?` is used from there on.
    fn need_solid(&mut self, value: &Value, ty: &Type) -> bool {
        match ty {
            Type::Variant => self.error(value.span, format!("{} could be anything: check its type first", self.short_text(value))),
            Type::Null | Type::Nullable(_) => self.error(value.span, format!("{} can be null", self.short_text(value))),
            Type::Void => self.error(value.span, format!("{} gives nothing back", self.short_text(value))),
            _ => return true,
        }
        false
    }

    pub(super) fn binary(&mut self, value: &Value, operator: Operator, left: &Value, right: &Value, inside_int: bool) -> Type {
        self.inside_int = inside_int;
        let a = self.value(left, None);
        self.inside_int = inside_int;
        let b = self.value(right, None);
        self.inside_int = false;
        if a.is_unknown() || b.is_unknown() || !self.need_solid(left, &a) || !self.need_solid(right, &b) {
            return if operator.is_comparison() { Type::Bool } else { Type::Unknown };
        }
        let ty = self.result(operator, &a, &b);
        if operator == Operator::Divide && a == Type::Int && b == Type::Int && !inside_int {
            let whole = match (flow::constant(left), flow::constant(right)) {
                (Some(a), Some(b)) => b != 0.0 && a % b == 0.0,
                _ => false,
            };
            if !whole {
                self.warn(value.span, "whole_division", format!("{} loses what's after the dot", self.short_text(value)));
            }
        }
        if matches!(operator, Operator::Divide | Operator::Remainder) && b == Type::Int && flow::constant(right) == Some(0.0) {
            self.error(right.span, "nothing can be divided by 0");
        }
        ty.unwrap_or_else(|| {
            let text = a == Type::Text || b == Type::Text;
            let message = if text && operator == Operator::Add {
                "to put a value in a text, write $\"text {value}\"".to_string()
            } else {
                format!("{} doesn't work between {} and {}", operator.text(), self.world.a(&a), self.world.a(&b))
            };
            self.error(value.span, message);
            if operator.is_comparison() { Type::Bool } else { Type::Unknown }
        })
    }

    /// What `a + b` gives, or `None` when it can't be done.
    pub(super) fn result(&self, operator: Operator, a: &Type, b: &Type) -> Option<Type> {
        use Operator::*;
        let number = |t: &Type| match t {
            Type::Enum(e) if self.world.enumeration(*e).is_godot => Type::Int,
            _ => t.clone(),
        };
        if let (Type::Enum(x), Type::Enum(y)) = (a, b) {
            if x == y && (matches!(operator, BitAnd | BitOr | BitXor) && self.world.enumeration(*x).is_godot) {
                return Some(a.clone());
            }
            if x == y && operator.is_comparison() {
                return Some(Type::Bool);
            }
        }
        let (a, b) = (number(a), number(b));
        match (&a, &b, operator) {
            (Type::Int, Type::Int, _) => return Some(if operator.is_comparison() { Type::Bool } else { Type::Int }),
            (Type::Int | Type::Float, Type::Int | Type::Float, _) => match operator {
                Add | Subtract | Multiply | Divide | Remainder => return Some(Type::Float),
                _ if operator.is_comparison() => return Some(Type::Bool),
                _ => return None,
            },
            (Type::List(x), Type::List(y), Add) => {
                return (self.fit(y, x) == Fit::Yes || self.fit(x, y) == Fit::Yes)
                    .then(|| if self.fit(y, x) == Fit::Yes { a.clone() } else { b.clone() });
            }
            (Type::Text, _, Remainder) => return None,
            _ => {}
        }
        let name = match &a {
            Type::Int => "int",
            Type::Float => "float",
            Type::Text => "String",
            Type::Value(name) => name,
            _ => return None,
        };
        let operations = &self.world.godot.values.get(name)?.operations;
        let fits = |exact: bool| {
            operations.iter().find(|o| {
                let right = o.right.as_ref();
                o.sign == operator.text()
                    && right.is_some_and(|r| if exact { *r == b } else { *r != Type::Variant && self.fit(&b, r) == Fit::Yes })
            })
        };
        fits(true).or_else(|| fits(false)).map(|o| o.gives.clone())
    }

    pub(super) fn contains(&mut self, item: &Value, list: &Value) -> Type {
        let item_type = self.value(item, None);
        let ty = self.value(list, None);
        if self.need_solid(list, &ty) {
            let holds = match &ty {
                Type::Dictionary(pair) => Some(pair.0.clone()),
                Type::Text => Some(Type::Text),
                Type::Unknown => None,
                _ => list_item(&ty).or_else(|| {
                    self.error(list.span, format!("{} is {}, nothing can be in it", self.short_text(list), self.world.a(&ty)));
                    None
                }),
            };
            if let Some(holds) = holds {
                self.check_comparable(item.span, &holds, &item_type);
            }
        }
        Type::Bool
    }
}

/// The value inside brackets, when that's all there is.
fn same_inside(value: &Value) -> Option<&Value> {
    match &value.kind {
        ValueKind::Group(inner) => Some(inner),
        _ => None,
    }
}
