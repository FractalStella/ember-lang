//! Which functions wait: those with an `await` that isn't inside something that runs later.

use crate::ast::{Body, ValueKind};
use crate::walk::{self, Part};

pub fn body(body: &Body) -> bool {
    let mut found = false;
    walk::body(body, &mut |part| {
        found |= matches!(part, Part::Value(v) if matches!(v.kind, ValueKind::Await(_) | ValueKind::AwaitTween(_)));
        !walk::runs_later(part)
    });
    found
}
