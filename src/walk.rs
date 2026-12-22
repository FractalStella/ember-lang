//! Visits everything inside a piece of code, in the order written.

use crate::ast::*;

#[derive(Clone, Copy)]
pub enum Part<'a> {
    Statement(&'a Statement),
    Value(&'a Value),
}

/// Called with each part. Says whether to look inside it.
type Visit<'v, 'a> = &'v mut dyn FnMut(Part<'a>) -> bool;

/// All the code in a class.
pub fn class<'a>(class: &'a Class, visit: Visit<'_, 'a>) {
    class.members.iter().for_each(|m| member(m, visit));
}

pub fn member<'a>(m: &'a Member, visit: Visit<'_, 'a>) {
    m.tags.iter().flat_map(|t| &t.arguments).for_each(|a| value(&a.value, visit));
    match &m.kind {
        MemberKind::Field(f) => {
            f.value.iter().for_each(|v| value(v, visit));
            stays(f.stays.as_deref(), visit);
            f.get.iter().for_each(|b| body(b, visit));
            f.set.iter().for_each(|s| body(&s.body, visit));
        }
        MemberKind::Function(f) => function(f, visit),
        MemberKind::Constructor { function: f, base } => {
            base.iter().flatten().for_each(|a| value(&a.value, visit));
            function(f, visit);
        }
        MemberKind::When(w) => {
            value(&w.source, visit);
            body(&w.body, visit);
        }
        MemberKind::Timed(s) => statement(s, visit),
        MemberKind::State(s) => s.members.iter().for_each(|m| member(m, visit)),
        MemberKind::Enum(e) => e.values.iter().filter_map(|(_, v)| v.as_ref()).for_each(|v| value(v, visit)),
        MemberKind::Signal { .. } => {}
    }
}

fn function<'a>(f: &'a Function, visit: Visit<'_, 'a>) {
    f.parameters.iter().filter_map(|p| p.default.as_ref()).for_each(|v| value(v, visit));
    f.body.iter().for_each(|b| body(b, visit));
}

pub fn body<'a>(body: &'a Body, visit: Visit<'_, 'a>) {
    match body {
        Body::Block(b) => block(b, visit),
        Body::Line(line) => statement(line, visit),
    }
}

pub fn block<'a>(block: &'a Block, visit: Visit<'_, 'a>) {
    block.statements.iter().for_each(|s| statement(s, visit));
}

pub fn statement<'a>(s: &'a Statement, visit: Visit<'_, 'a>) {
    if !visit(Part::Statement(s)) {
        return;
    }
    match &s.kind {
        StatementKind::Block(b) => block(b, visit),
        StatementKind::Variable(v) => {
            v.value.iter().for_each(|x| value(x, visit));
            stays(v.stays.as_deref(), visit);
            v.otherwise.iter().for_each(|x| statement(x, visit));
        }
        StatementKind::If { condition, then, otherwise } => {
            value(condition, visit);
            statement(then, visit);
            otherwise.iter().for_each(|x| statement(x, visit));
        }
        StatementKind::While { condition, body } => {
            value(condition, visit);
            statement(body, visit);
        }
        StatementKind::For { list, body, .. } => {
            value(list, visit);
            statement(body, visit);
        }
        StatementKind::Switch { value: v, arms } => {
            value(v, visit);
            for arm in arms {
                arm.patterns.iter().for_each(|x| value(x, visit));
                statement(&arm.body, visit);
            }
        }
        StatementKind::Return(v) => v.iter().for_each(|x| value(x, visit)),
        StatementKind::ReturnAfter(after) => statement(after, visit),
        StatementKind::After { time, body } | StatementKind::Every { time, body } => {
            value(time, visit);
            statement(body, visit);
        }
        StatementKind::Tween(t) => tween(t, visit),
        StatementKind::Cooldown { time, otherwise } => {
            value(time, visit);
            otherwise.iter().for_each(|x| statement(x, visit));
        }
        StatementKind::Check(v) | StatementKind::Value(v) | StatementKind::Step { target: v, .. } => value(v, visit),
        StatementKind::Assign { target, value: v, .. } => {
            value(target, visit);
            value(v, visit);
        }
        StatementKind::Break | StatementKind::Continue | StatementKind::Go(_) | StatementKind::Missing => {}
    }
}

fn stays<'a>(stays: Option<&'a Stays>, visit: Visit<'_, 'a>) {
    if let Some(stays) = stays {
        value(&stays.low, visit);
        value(&stays.high, visit);
    }
}

fn tween<'a>(t: &'a Tween, visit: Visit<'_, 'a>) {
    [&t.target, &t.to, &t.time].into_iter().for_each(|x| value(x, visit));
}

pub fn value<'a>(v: &'a Value, visit: Visit<'_, 'a>) {
    if !visit(Part::Value(v)) {
        return;
    }
    match &v.kind {
        ValueKind::Filled(pieces) => pieces.iter().for_each(|p| {
            if let FilledPiece::Value { value: x, .. } = p {
                value(x, visit);
            }
        }),
        ValueKind::Member { target, .. } => value(target, visit),
        ValueKind::Call { function, arguments } => {
            value(function, visit);
            arguments.iter().for_each(|a| value(&a.value, visit));
        }
        ValueKind::Index { target: a, index: b }
        | ValueKind::Binary { left: a, right: b, .. }
        | ValueKind::In { item: a, list: b, .. }
        | ValueKind::Fallback { value: a, otherwise: b } => {
            value(a, visit);
            value(b, visit);
        }
        ValueKind::Prefix { value: x, .. }
        | ValueKind::Is { value: x, .. }
        | ValueKind::As { value: x, .. }
        | ValueKind::Await(x)
        | ValueKind::Group(x) => value(x, visit),
        ValueKind::Choice { condition, yes, no } => [condition, yes, no].into_iter().for_each(|x| value(x, visit)),
        ValueKind::AwaitTween(t) => tween(t, visit),
        ValueKind::List(items) => items.iter().for_each(|x| value(x, visit)),
        ValueKind::Dictionary(pairs) => pairs.iter().for_each(|(k, x)| {
            value(k, visit);
            value(x, visit);
        }),
        ValueKind::New { arguments, fields, .. } => {
            arguments.iter().for_each(|a| value(&a.value, visit));
            fields.iter().for_each(|(_, x)| value(x, visit));
        }
        ValueKind::Lambda { body: b, .. } => body(b, visit),
        ValueKind::Switch { value: x, arms } => {
            value(x, visit);
            for (patterns, x) in arms {
                patterns.iter().for_each(|x| value(x, visit));
                value(x, visit);
            }
        }
        ValueKind::Int(_)
        | ValueKind::Float(_)
        | ValueKind::Seconds(_)
        | ValueKind::Degrees(_)
        | ValueKind::Text(_)
        | ValueKind::Bool(_)
        | ValueKind::Null
        | ValueKind::This
        | ValueKind::Base
        | ValueKind::Name(_)
        | ValueKind::Node { .. }
        | ValueKind::Missing => {}
    }
}

/// Whether a part starts code of its own, that runs at another time than what is around it.
pub fn runs_later(part: Part) -> bool {
    match part {
        Part::Statement(s) => matches!(s.kind, StatementKind::After { .. } | StatementKind::Every { .. }),
        Part::Value(v) => matches!(v.kind, ValueKind::Lambda { .. }),
    }
}
