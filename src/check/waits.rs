//! Which functions wait: those with an `await` that isn't inside something that runs later.

use crate::ast::{Body, Statement, ValueKind};
use crate::walk::{self, Part};

pub fn body(body: &Body) -> bool {
    waits(|visit| walk::body(body, visit))
}

pub fn statement(statement: &Statement) -> bool {
    waits(|visit| walk::statement(statement, visit))
}

fn waits(walk: impl FnOnce(&mut dyn FnMut(Part) -> bool)) -> bool {
    let mut found = false;
    walk(&mut |part| {
        found |= matches!(part, Part::Value(v) if matches!(v.kind, ValueKind::Await(_) | ValueKind::AwaitTween(_)));
        !walk::runs_later(part)
    });
    found
}
