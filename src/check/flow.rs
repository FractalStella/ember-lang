//! What is known at one point of a function: which checks were made, which variables have a value.

use crate::ast::{Id, Operator, StatementKind, Value, ValueKind};
use crate::types::Type;
use crate::walk::{self, Part};
use std::collections::{HashMap, HashSet};

/// What a check told about a variable or field.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact {
    pub ty: Type,
    /// An `await` came after the check.
    pub is_old: bool,
    /// How the code writes it, `hold.held`.
    pub written: String,
}

#[derive(Clone, Debug, Default)]
pub struct Flow {
    /// By path: `12` for the variable with that id, `this.hold.held` for a field.
    pub facts: HashMap<String, Fact>,
    /// Variables without a value so far.
    pub unset: HashSet<Id>,
    /// Paths that `queue_free()` was called on.
    pub destroyed: HashSet<String>,
    /// Nothing runs after this point.
    pub ended: bool,
}

impl Flow {
    /// What holds after two ways came together.
    pub fn join(self, other: Flow) -> Flow {
        if self.ended {
            return other;
        }
        if other.ended {
            return self;
        }
        let mut facts = self.facts;
        facts.retain(|path, fact| other.facts.get(path).is_some_and(|o| o.ty == fact.ty));
        for (path, fact) in &mut facts {
            fact.is_old |= other.facts[path].is_old;
        }
        let destroyed = self.destroyed.intersection(&other.destroyed).cloned().collect();
        Flow { facts, unset: self.unset.union(&other.unset).copied().collect(), destroyed, ended: false }
    }

    /// The variable or field got a new value: nothing is known of it any more, nor of what is inside it.
    pub fn forget(&mut self, path: &str) {
        let inside = format!("{path}.");
        self.facts.retain(|p, _| p != path && !p.starts_with(&inside));
        self.destroyed.retain(|p| p != path && !p.starts_with(&inside));
    }

    pub fn age(&mut self) {
        self.facts.values_mut().for_each(|f| f.is_old = true);
    }

    /// Forgets what code that runs again, or later, could have changed.
    pub fn forget_written(&mut self, names: &HashSet<String>) {
        let changed = |written: &str| {
            names.iter().any(|n| written == n || written.strip_prefix(n.as_str()).is_some_and(|rest| rest.starts_with('.')))
        };
        self.facts.retain(|_, fact| !changed(&fact.written));
    }
}

/// How a variable or field is written, without `this.`. `None` for anything else.
pub fn written(value: &Value) -> Option<String> {
    match &value.kind {
        ValueKind::Name(name) => Some(name.clone()),
        ValueKind::Member { target, name, .. } if matches!(target.kind, ValueKind::This) => Some(name.text.clone()),
        ValueKind::Member { target, name, .. } => Some(format!("{}.{}", written(target)?, name.text)),
        ValueKind::Group(inner) => written(inner),
        _ => None,
    }
}

/// Everything a piece of code gives a new value, as written.
pub fn changed_in(visit: impl FnOnce(&mut dyn FnMut(Part) -> bool)) -> HashSet<String> {
    let mut out = HashSet::new();
    visit(&mut |part| {
        if let Part::Statement(s) = part
            && let StatementKind::Assign { target, .. } | StatementKind::Step { target, .. } = &s.kind
        {
            out.extend(written(target));
        }
        true
    });
    out
}

pub fn changed_in_statement(statement: &crate::ast::Statement) -> HashSet<String> {
    changed_in(|visit| walk::statement(statement, visit))
}

/// A number the compiler can work out by itself.
pub fn constant(value: &Value) -> Option<f64> {
    Some(match &value.kind {
        ValueKind::Int(n) => *n as f64,
        ValueKind::Float(n) | ValueKind::Seconds(n) => *n,
        ValueKind::Degrees(n) => n.to_radians(),
        ValueKind::Group(inner) => constant(inner)?,
        ValueKind::Prefix { operator: Operator::Negative, value } => -constant(value)?,
        ValueKind::Binary { operator, left, right } => {
            let (a, b) = (constant(left)?, constant(right)?);
            match operator {
                Operator::Add => a + b,
                Operator::Subtract => a - b,
                Operator::Multiply => a * b,
                _ => return None,
            }
        }
        _ => return None,
    })
}
