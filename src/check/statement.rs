//! Checks what happens inside functions.

use super::fit::{Fit, list_item};
use super::flow::{self, Flow};
use super::notes::Use;
use super::world::{self, MemberKind};
use super::{Around, Checker, Limit};
use crate::ast::*;
use crate::source::Span;
use crate::types::{ClassId, Type};
use crate::walk::{self, Part};

/// Godot's transitions, for `tween ... with bounce`.
pub const TRANSITIONS: &[&str] =
    &["linear", "sine", "quint", "quart", "quad", "expo", "elastic", "cubic", "circ", "bounce", "back", "spring"];

/// List functions that change the list.
const CHANGES_LIST: &[&str] = &[
    "append",
    "append_array",
    "push_back",
    "push_front",
    "insert",
    "erase",
    "remove_at",
    "clear",
    "pop_back",
    "pop_front",
    "pop_at",
    "resize",
];

impl<'p> Checker<'_, 'p> {
    pub(super) fn body(&mut self, body: &Body) {
        match body {
            Body::Block(block) => self.block(block),
            Body::Line(line) => self.statement(line),
        }
    }

    pub(super) fn block(&mut self, block: &Block) {
        self.in_scope(|c| {
            let mut told = false;
            for (i, statement) in block.statements.iter().enumerate() {
                if c.flow.ended && !told {
                    c.warn(statement.span, "unreachable", "this never runs");
                    told = true;
                }
                let first = block.statements[..i].iter().all(|s| matches!(s.kind, StatementKind::Check(_)));
                if matches!(statement.kind, StatementKind::Cooldown { .. }) && !(first && c.scopes.len() == 2 && c.function.depth == 0) {
                    c.error(statement.span, "cooldown must be the first line");
                }
                c.statement(statement);
            }
        });
    }

    pub(super) fn statement(&mut self, statement: &Statement) {
        let span = statement.span;
        match &statement.kind {
            StatementKind::Block(block) => self.block(block),
            StatementKind::Variable(variable) => self.variable_statement(variable, span),
            StatementKind::If { condition, then, otherwise } => {
                let (yes, no) = self.condition(condition);
                self.warn_if_constant(condition);
                self.flow = yes;
                self.in_scope(|c| c.statement(then));
                let after = std::mem::replace(&mut self.flow, no);
                if let Some(otherwise) = otherwise {
                    self.in_scope(|c| c.statement(otherwise));
                }
                let other = std::mem::take(&mut self.flow);
                // Both ended: what comes next never runs.
                self.flow = after.join(other);
            }
            StatementKind::While { condition, body } => self.while_loop(condition, body),
            StatementKind::For { variables, list, body } => self.for_loop(variables, list, body),
            StatementKind::Switch { value, arms } => self.switch(span, value, arms),
            StatementKind::Return(value) => self.return_statement(span, value.as_ref()),
            StatementKind::ReturnAfter(after) => {
                if self.function.gives.is_some() {
                    self.error(after.span, "a value must come after return here");
                }
                self.statement(after);
                self.flow.ended = true;
            }
            StatementKind::Break => {
                if self.function.around.is_empty() {
                    self.error(span, "there is nothing to break out of here");
                }
                let flow = self.flow.clone();
                if let Some(breaks) = self.function.breaks.last_mut() {
                    breaks.push(flow);
                }
                self.flow.ended = true;
            }
            StatementKind::Continue => {
                if !self.function.around.contains(&Around::Loop) {
                    self.error(span, "continue only works in a loop");
                }
                self.flow.ended = true;
            }
            StatementKind::Go(name) => self.go(name, span),
            StatementKind::After { time, body } => self.timed("after", span, time, body),
            StatementKind::Every { time, body } => self.timed("every", span, time, body),
            StatementKind::Tween(tween) => self.tween(tween, span),
            StatementKind::Cooldown { time, otherwise } => self.cooldown(span, time, otherwise.as_deref()),
            StatementKind::Check(value) => {
                let (yes, _) = self.condition(value);
                self.warn_if_constant(value);
                self.checks.push((self.file, value.clone()));
                self.flow = yes;
            }
            StatementKind::Assign { target, operator, value } => self.assign(target, *operator, value),
            StatementKind::Step { target, up } => {
                let ty = self.value(target, None);
                if let Some(declared) = self.note().narrowed.get(&target.id).cloned() {
                    self.note().types[target.id as usize] = declared;
                }
                self.assignable(target, &ty);
                if !ty.is_number() && !ty.is_unknown() {
                    self.error(
                        span,
                        format!("{} needs a number, {} is {}", if *up { "++" } else { "--" }, self.short_text(target), self.world.a(&ty)),
                    );
                }
                self.recounted(target, &ty);
            }
            StatementKind::Value(value) => self.value_statement(value),
            StatementKind::Missing => {}
        }
    }

    fn value_statement(&mut self, value: &Value) {
        let does_something = match &value.kind {
            ValueKind::Call { .. } | ValueKind::Await(_) | ValueKind::AwaitTween(_) | ValueKind::Missing => true,
            // Half-written code has its own problem already.
            ValueKind::Member { name, .. } => name.text.is_empty(),
            _ => false,
        };
        self.is_statement = Some(value.id);
        let ty = self.value(value, None);
        self.is_statement = None;
        if !does_something {
            let message = match ty {
                Type::Function(_) => format!("{} isn't called: add ( )", self.short_text(value)),
                _ => "this does nothing".to_string(),
            };
            self.error(value.span, message);
        }
    }

    /// `if (true)`: a condition that can't change.
    fn warn_if_constant(&mut self, value: &Value) {
        if let ValueKind::Bool(b) = value.inner().kind {
            self.warn(value.span, "always_true", format!("this is always {b}"));
        }
    }

    fn return_statement(&mut self, span: Span, value: Option<&Value>) {
        if let Some(mut found) = self.function.found.take() {
            // A small function: finds out what it gives.
            found.push(value.map_or(Type::Void, |v| self.value(v, None)));
            self.function.found = Some(found);
            self.flow.ended = true;
            return;
        }
        match (self.function.gives.clone(), value) {
            (Some(gives), Some(value)) => {
                self.give(value, &gives, "");
            }
            (Some(gives), None) => self.error(span, format!("{} must give {}", self.function.name, self.world.a(&gives))),
            (None, Some(value)) => {
                if matches!(value.kind, ValueKind::Call { .. } | ValueKind::Await(_) | ValueKind::AwaitTween(_)) {
                    self.is_statement = Some(value.id);
                    self.value(value, None);
                    self.is_statement = None;
                } else {
                    self.value(value, None);
                    self.error(value.span, format!("{} is void: it gives nothing back", self.function.name));
                }
            }
            (None, None) => {}
        }
        self.flow.ended = true;
    }

    fn variable_statement(&mut self, variable: &Variable, span: Span) {
        let name = &variable.name;
        let mut ty = variable.ty.as_ref().map(|t| self.resolve(t));
        if ty == Some(Type::Void) {
            self.error(name.span, "void is only for functions");
            ty = Some(Type::Unknown);
        }
        let mut known = None;
        if let Some(value) = &variable.value {
            if let Some(otherwise) = &variable.otherwise {
                let wanted = ty.clone().map(|t| t.solid().nullable());
                let given = match &wanted {
                    Some(wanted) => self.give(value, wanted, &name.text),
                    None => self.value(value, None),
                };
                if !given.is_nullable() && !given.is_unknown() && !self.may_be_empty(value) {
                    self.warn(otherwise.span, "always_true", "this never happens: the value is never null");
                }
                let after = self.flow.clone();
                self.statement(otherwise);
                if !self.flow.ended {
                    self.error(otherwise.span, "after else comes return, break, continue or go");
                }
                self.flow = after;
                ty = ty.or(Some(given.solid())).map(|t| t.solid());
            } else if let Some(ty) = &ty {
                known = Some(self.give(value, ty, &name.text));
            } else {
                let given = self.value(value, None);
                self.check_var(name, value, &given);
                ty = Some(if matches!(given, Type::Null | Type::Void | Type::Name(_)) { Type::Unknown } else { given });
            }
        } else if variable.is_const || variable.ty.is_none() {
            self.error(name.span, format!("{} needs a value", name.text));
        }
        let ty = ty.unwrap_or(Type::Unknown);
        self.declare(name, variable.id, ty.clone());
        let limits = variable.stays.as_ref().and_then(|s| self.stays(s, &ty, &name.text));
        let unset = variable.value.is_none();
        if let Some(v) = self.variable(&name.text) {
            v.is_const = variable.is_const;
            v.limits = limits;
        }
        if let (Some(value), Some(limits)) = (&variable.value, limits) {
            self.check_limits(&name.text, value, limits);
        }
        if unset {
            self.flow.unset.insert(variable.id);
        }
        if let Some(known) = known {
            self.learn_given(&variable.id.to_string(), &name.text, &ty, &known);
        }
        if variable.stays.is_some() && unset {
            self.error(span, format!("{} needs a value", name.text));
        }
    }

    /// `Player? target = player;`: not null until something else is put in it.
    fn learn_given(&mut self, path: &str, written: &str, declared: &Type, given: &Type) {
        if matches!(declared, Type::Nullable(_)) && !given.is_nullable() && !given.is_unknown() {
            let fact = flow::Fact { ty: declared.solid(), is_old: false, written: written.to_string() };
            self.flow.facts.insert(path.to_string(), fact);
        }
    }

    fn check_var(&mut self, name: &Name, value: &Value, given: &Type) {
        let uses_type = |c: &mut Self, id| matches!(c.note().uses.get(&id), Some(Use::Type(_)));
        let is_clear = match &value.inner().kind {
            ValueKind::New { .. } | ValueKind::As { .. } | ValueKind::Missing => true,
            ValueKind::Int(_) | ValueKind::Float(_) | ValueKind::Text(_) | ValueKind::Filled(_) | ValueKind::Bool(_) => true,
            ValueKind::Seconds(_) | ValueKind::Degrees(_) => true,
            ValueKind::Call { function, .. } => uses_type(self, function.id),
            ValueKind::Member { target, .. } => uses_type(self, target.id),
            ValueKind::Lambda { .. } => {
                self.error(value.span, "write the type of a small function: Action or Func<int, bool>");
                true
            }
            _ => false,
        };
        match given {
            Type::Null => self.error(name.span, format!("write the type of {}: null fits any", name.text)),
            Type::Void => self.error(value.span, format!("{} gives nothing back", self.short_text(value))),
            Type::Name(_) => self.error(value.span, format!("{} is a type, not a value", self.short_text(value))),
            _ if !is_clear && !given.is_unknown() => {
                self.warn(name.span, "unclear_var", format!("write the type: {} {}", self.world.type_name(given), name.text));
            }
            _ => {}
        }
    }

    // Changing things

    fn assign(&mut self, target: &Value, operator: Option<Operator>, value: &Value) {
        if operator.is_none() {
            // Giving a value isn't reading one: neither "no value yet" nor what a check said matters.
            if let ValueKind::Name(name) = &target.kind
                && let Some(id) = self.variable(name).map(|v| v.id)
            {
                self.flow.unset.remove(&id);
            }
        }
        let was_used = match &target.kind {
            ValueKind::Name(name) => self.variable(name).map(|v| v.is_used),
            _ => None,
        };
        let seen = self.value(target, None);
        if let (Some(false), None, ValueKind::Name(name)) = (was_used, operator, &target.kind)
            && let Some(variable) = self.variable(name)
        {
            variable.is_used = false;
        }
        let declared = self.note().narrowed.remove(&target.id).unwrap_or(seen.clone());
        self.note().types[target.id as usize] = declared.clone();
        self.assignable(target, &declared);
        let name = match &target.kind {
            ValueKind::Name(name) => name.clone(),
            ValueKind::Member { name, .. } => name.text.clone(),
            _ => String::new(),
        };
        let Some(operator) = operator else {
            // Godot's own object properties can all be emptied.
            let empties = declared.class().is_some()
                && matches!(self.note().uses.get(&target.id), Some(Use::Member { member, .. }) if matches!(&member.kind, MemberKind::Field(f) if f.is_godot));
            let to = if empties { declared.clone().nullable() } else { declared.clone() };
            let given = self.give(value, &to, &name);
            if let Some(limits) = self.limits_of(target) {
                self.check_limits(&name, value, limits);
            }
            self.changed(target, Some((&to, &given)));
            return;
        };
        let given = self.value(value, None);
        self.recounted(target, &seen);
        if seen.is_unknown() || given.is_unknown() {
            return;
        }
        if seen.is_nullable() || given.is_nullable() {
            let (which, ty) = if seen.is_nullable() { (target, &seen) } else { (value, &given) };
            let problem = if *ty == Type::Variant { "could be anything: check its type first" } else { "can be null" };
            self.error(which.span, format!("{} {problem}", self.short_text(which)));
            return;
        }
        match self.result(operator, &seen, &given) {
            None if seen == Type::Text => {
                self.error(value.span, format!("{name} is a string, this is {}: write $\"{{...}}\"", self.world.a(&given)));
            }
            None => self.error(
                value.span,
                format!("{}= doesn't work between {} and {}", operator.text(), self.world.a(&seen), self.world.a(&given)),
            ),
            Some(result) if self.fit(&result, &declared) != Fit::Yes => {
                self.error(value.span, format!("{name} is {}, this gives {}", self.world.a(&declared), self.world.a(&result)));
            }
            Some(_) if operator == Operator::Divide && seen == Type::Int && given == Type::Int => {
                self.warn(value.span, "whole_division", format!("{name} loses what's after the dot"));
            }
            Some(_) => {}
        }
    }

    /// After `+=` or `++`: the new value is of the type the old one had.
    fn recounted(&mut self, target: &Value, seen: &Type) {
        let declared = self.note().ty(target.id).clone();
        self.changed(target, Some((&declared, seen)));
    }

    /// Notes that a variable or field got a new value. `given` is the type of the place and of the value.
    fn changed(&mut self, target: &Value, given: Option<(&Type, &Type)>) {
        if let ValueKind::Name(name) = &target.kind
            && let Some(variable) = self.variable(name)
        {
            variable.is_changed = true;
        }
        if let Some(Use::Member { member, .. }) = self.note().uses.get(&target.id).cloned()
            && let Some(owner) = member.owner
        {
            self.filled.insert((owner, member.name.clone()));
        }
        let Some(path) = self.path(target) else { return };
        self.flow.forget(&path);
        if let Some((declared, given)) = given {
            let written = flow::written(target).unwrap_or_default();
            self.learn_given(&path, &written, declared, given);
        }
    }

    fn assignable(&mut self, target: &Value, ty: &Type) {
        if let ValueKind::Name(name) = &target.kind
            && self.variable(name).is_some_and(|v| v.is_const)
        {
            self.error(target.span, format!("{name} is const"));
            return;
        }
        let used = self.note().uses.get(&target.id).cloned();
        match (&target.kind, used) {
            (_, Some(Use::Local(_))) | (ValueKind::Missing, _) => {}
            (_, Some(Use::Member { member, .. })) => match &member.kind {
                MemberKind::Field(field) if field.is_readonly => {
                    let in_constructor = self.function.limit == Limit::Constructor && member.owner == self.class;
                    if !in_constructor {
                        self.error(target.span, format!("{} is readonly", member.name));
                    }
                }
                MemberKind::Field(_) => {
                    // `get_child(0).position.x = 1`: fine for an object, lost for a copied value.
                }
                MemberKind::Constant(_) | MemberKind::Enum(_) => self.error(target.span, format!("{} is const", member.name)),
                MemberKind::Function(_) => self.error(target.span, format!("{} is a function", member.name)),
                MemberKind::Signal(_) => self.error(target.span, format!("{} is a signal: use {}.connect(...)", member.name, member.name)),
            },
            (_, Some(Use::CurrentState)) => self.error(target.span, "write go to change the state"),
            (ValueKind::Member { target: inner, name, .. }, Some(Use::ValueMember)) => {
                let holder = self.note().ty(inner.id).solid();
                let is_property = matches!(ty, Type::Function(_)) || matches!(holder, Type::Name(_));
                if is_property {
                    self.error(target.span, format!("{} can't be changed", name.text));
                } else if matches!(inner.inner().kind, ValueKind::Call { .. }) {
                    self.error(target.span, format!("{} is a copy, so changing it does nothing", self.short_text(inner)));
                } else {
                    // `position.x = 1` changes position.
                    let inner_type = holder;
                    self.assignable(inner, &inner_type);
                }
            }
            (ValueKind::Index { target: list, .. }, _) => self.not_in_const(list, target.span),
            _ if ty.is_unknown() => {}
            _ => self.error(target.span, format!("{} can't be changed", self.short_text(target))),
        }
    }

    /// `NAMES[0] = "x"`, with a const list.
    pub(super) fn not_in_const(&mut self, holder: &Value, span: Span) {
        let is_const = match self.note().uses.get(&holder.inner().id) {
            Some(Use::Member { member, .. }) => matches!(member.kind, MemberKind::Constant(_)),
            _ => false,
        };
        if is_const {
            self.error(span, format!("{} is const", self.short_text(holder)));
        } else if let ValueKind::Index { target, .. } = &holder.inner().kind {
            self.not_in_const(target, span);
        }
    }

    // Limits

    /// Checks `stays 0 to 10` and gives the two numbers when they are known.
    pub(super) fn stays(&mut self, stays: &Stays, ty: &Type, name: &str) -> Option<(f64, f64)> {
        if !ty.is_number() {
            if !ty.is_unknown() {
                self.error(stays.low.span, format!("stays needs a number, {name} is {}", self.world.a(ty)));
            }
            return None;
        }
        self.give(&stays.low, ty, "the first limit");
        self.give(&stays.high, ty, "the second limit");
        let limits = (flow::constant(&stays.low)?, flow::constant(&stays.high)?);
        if limits.0 > limits.1 {
            self.error(stays.low.span.to(stays.high.span), "the first limit is higher than the second");
            return None;
        }
        Some(limits)
    }

    fn limits_of(&mut self, target: &Value) -> Option<(f64, f64)> {
        match self.note().uses.get(&target.id).cloned()? {
            Use::Local(_) => match &target.kind {
                ValueKind::Name(name) => self.variable(name)?.limits,
                _ => None,
            },
            Use::Member { member, state } => {
                let field = self.written_field(member.owner?, state.as_deref(), &member.name)?;
                let stays = field.stays.as_ref()?;
                Some((flow::constant(&stays.low)?, flow::constant(&stays.high)?))
            }
            _ => None,
        }
    }

    fn written_field(&self, class: ClassId, state: Option<&str>, name: &str) -> Option<&'p Field> {
        self.world.written_members(class, state).into_iter().find_map(|m| match &m.kind {
            crate::ast::MemberKind::Field(f) if f.name.text == name => Some(f),
            _ => None,
        })
    }

    pub(super) fn check_limits(&mut self, name: &str, value: &Value, (low, high): (f64, f64)) {
        if let Some(n) = flow::constant(value).filter(|n| *n < low || *n > high) {
            let limit = if n < low { low } else { high };
            self.warn(value.span, "out_of_limits", format!("{name} stays {low} to {high}, so this becomes {limit}"));
        }
    }

    // Loops and choices

    fn in_loop(&mut self, around: Around, run: impl FnOnce(&mut Self)) -> Vec<Flow> {
        self.function.around.push(around);
        self.function.breaks.push(Vec::new());
        self.in_scope(run);
        self.function.around.pop();
        self.function.breaks.pop().unwrap_or_default()
    }

    fn while_loop(&mut self, condition: &Value, body: &Statement) {
        self.flow.forget_written(&flow::changed_in_statement(body));
        let (yes, no) = self.condition(condition);
        let forever = matches!(condition.inner().kind, ValueKind::Bool(true));
        if forever && !has_way_out(body) {
            self.warn(condition.span, "endless_loop", "this loop never ends, and the game hangs");
        }
        self.flow = yes;
        let breaks = self.in_loop(Around::Loop, |c| c.statement(body));
        let after = if forever { Flow { ended: true, ..no } } else { no };
        self.flow = breaks.into_iter().fold(after, Flow::join);
    }

    fn for_loop(&mut self, variables: &[Parameter], list: &Value, body: &Statement) {
        let ty = self.value(list, None);
        if ty.is_nullable() {
            let problem = if ty == Type::Variant { "could be anything: check its type first" } else { "can be null" };
            self.error(list.span, format!("{} {problem}", self.short_text(list)));
        }
        let items: Vec<Type> = match ty.solid() {
            Type::Int => vec![Type::Int],
            Type::Text => vec![Type::Text],
            Type::Dictionary(pair) => vec![pair.0.clone(), pair.1.clone()],
            Type::Unknown | Type::Variant => vec![Type::Unknown; 2],
            solid => match list_item(&solid) {
                Some(item) => vec![item],
                None => {
                    self.error(list.span, format!("{} is {}, not a list", self.short_text(list), self.world.a(&ty)));
                    vec![Type::Unknown; 2]
                }
            },
        };
        if variables.len() > items.len() {
            self.error(variables[items.len()].name.span, "only a dictionary gives two things at a time");
        }
        let types: Vec<Type> = variables.iter().map(|v| self.resolve(&v.ty)).collect();
        for ((variable, ty), item) in variables.iter().zip(&types).zip(&items) {
            let message = match self.fit(item, ty) {
                Fit::Yes => continue,
                Fit::Maybe => format!("not everything in here is {}: add .of_type({})", self.world.a(ty), self.world.type_name(ty)),
                Fit::Null => format!("something in here can be null: write {}", self.world.type_name(&ty.clone().nullable())),
                Fit::Anything => "this list could hold anything: write Variant and check it inside".to_string(),
                Fit::No => format!("{} is {}, but this gives {}", variable.name.text, self.world.a(ty), self.world.a(item)),
            };
            self.error(variable.ty.span.to(variable.name.span), message);
        }
        self.warn_list_changes(list, body);
        self.flow.forget_written(&flow::changed_in_statement(body));
        let before = self.flow.clone();
        let breaks = self.in_loop(Around::Loop, |c| {
            for (variable, ty) in variables.iter().zip(&types) {
                c.declare(&variable.name, variable.id, ty.clone());
                if let Some(v) = c.variable(&variable.name.text) {
                    v.may_be_unused = true;
                }
            }
            c.statement(body);
        });
        self.flow = breaks.into_iter().fold(before, Flow::join);
    }

    fn warn_list_changes(&mut self, list: &Value, body: &Statement) {
        let Some(name) = flow::written(list) else { return };
        let mut found = None;
        walk::statement(body, &mut |part| {
            if let Part::Value(Value { kind: ValueKind::Call { function, .. }, span, .. }) = part
                && let ValueKind::Member { target, name: called, .. } = &function.kind
                && CHANGES_LIST.contains(&called.text.as_str())
                && flow::written(target).as_ref() == Some(&name)
            {
                found.get_or_insert(*span);
            }
            true
        });
        if let Some(span) = found {
            self.warn(span, "list_changed", format!("this changes {name} while going through it"));
        }
    }

    fn switch(&mut self, span: Span, value: &Value, arms: &[Arm]) {
        let ty = self.value(value, None);
        let patterns: Vec<&[Value]> = arms.iter().map(|a| a.patterns.as_slice()).collect();
        self.patterns(span, &ty, &patterns, false);
        let covers_all =
            matches!(ty.solid(), Type::Enum(_)) || patterns.iter().any(|p| p.is_empty()) || (ty == Type::Bool && patterns.len() > 1);
        let before = self.flow.clone();
        let mut after = Flow { ended: covers_all, ..before.clone() };
        for arm in arms {
            self.flow = before.clone();
            let breaks = self.in_loop(Around::Switch, |c| c.statement(&arm.body));
            let ended = std::mem::take(&mut self.flow);
            after = breaks.into_iter().fold(after.join(ended), Flow::join);
        }
        self.flow = after;
    }

    // Game words

    fn go(&mut self, name: &Name, span: Span) {
        self.flow.ended = true;
        let Some(class) = self.class else { return };
        self.goes.insert(class);
        if self.function.limit == Limit::Exit {
            return self.error(span, "exit can't use go");
        }
        if self.function.gives.is_some() {
            return self.error(span, "go can't leave a function that gives a value");
        }
        if self.function.is_static {
            return self.error(span, "a static function can't use go");
        }
        if !name.text.is_empty() && !self.world.state_names(class).contains(&name.text.as_str()) {
            self.error(name.span, format!("{} has no state \"{}\"", self.world.class_name(class), name.text));
        }
    }

    pub(super) fn timed(&mut self, word: &'static str, span: Span, time: &Value, body: &Statement) {
        self.need_node(span, word);
        if self.function.is_static {
            self.error(span, format!("a static function can't use {word}"));
        }
        self.warn_every_frame(span, word);
        self.time(time);
        self.later(|c| {
            let before = (c.function.gives.take(), c.function.found.take(), c.function.limit, c.function.is_every_frame);
            c.function.limit = Limit::None;
            c.function.is_every_frame = false;
            if word == "every" {
                c.function.around.push(Around::Every);
                c.function.breaks.push(Vec::new());
            }
            c.in_scope(|c| c.statement(body));
            (c.function.gives, c.function.found, c.function.limit, c.function.is_every_frame) = before;
        });
    }

    fn cooldown(&mut self, span: Span, time: &Value, otherwise: Option<&Statement>) {
        if self.function.is_static {
            self.error(span, "a static function can't use cooldown");
        }
        self.time(time);
        match otherwise {
            Some(otherwise) => {
                let after = self.flow.clone();
                self.statement(otherwise);
                self.flow = after;
            }
            None if self.function.gives.is_some() => self.error(span, "cooldown needs an else here"),
            None => {}
        }
    }

    pub(super) fn tween(&mut self, tween: &Tween, span: Span) {
        self.need_node(span, "tween");
        self.warn_every_frame(span, "tween");
        let ty = self.value(&tween.target, None);
        let ty = self.note().narrowed.get(&tween.target.id).cloned().unwrap_or(ty);
        let mut root = &tween.target;
        while let ValueKind::Member { target, .. } | ValueKind::Group(target) = &root.kind {
            if self.note().ty(root.id).class().is_some() {
                break;
            }
            root = target;
        }
        if matches!(self.note().uses.get(&root.id), Some(Use::Local(_))) && self.note().ty(root.id).class().is_none() {
            self.error(tween.target.span, format!("tween needs a field, {} is only in this function", self.short_text(root)));
        } else {
            self.assignable(&tween.target, &ty);
        }
        const SMOOTH: &[&str] = &[
            "Vector2",
            "Vector3",
            "Vector4",
            "Color",
            "Quaternion",
            "Basis",
            "Transform2D",
            "Transform3D",
            "Rect2",
            "Vector2i",
            "Vector3i",
            "Vector4i",
        ];
        if !matches!(&ty, Type::Int | Type::Float | Type::Unknown) && !matches!(&ty, Type::Value(name) if SMOOTH.contains(name)) {
            self.error(tween.target.span, format!("tween can't change {} smoothly", self.world.a(&ty)));
        }
        self.give(&tween.to, &ty, &self.short_text(&tween.target).clone());
        self.time(&tween.time);
        if let Some(with) = &tween.with {
            let name = with.text.trim_end_matches("_in_out").trim_end_matches("_in").trim_end_matches("_out");
            if !TRANSITIONS.contains(&name) {
                let hint =
                    crate::source::closest(name, TRANSITIONS.iter().copied()).map(|t| format!(", did you mean {t}?")).unwrap_or_default();
                self.error(with.span, format!("there is no movement \"{}\"{hint}", with.text));
            }
        }
        self.changed(&tween.target, None);
    }

    // `check` can't change anything: it isn't there in the exported game.

    /// Runs after all files, because it looks into functions of any of them.
    pub(super) fn check_the_checks(&mut self) {
        for (file, value) in std::mem::take(&mut self.checks) {
            self.file = file;
            self.check_changes_nothing(&value);
        }
    }

    fn check_changes_nothing(&mut self, value: &Value) {
        let mut calls = Vec::new();
        walk::value(value, &mut |part| {
            if let Part::Value(Value { id, span, kind: ValueKind::Call { function, .. } }) = part {
                calls.push((*id, *span, function));
            }
            true
        });
        for (_, span, function) in calls {
            match self.effect(self.file, function, 0) {
                Effect::None => {}
                Effect::Unsure => self.warn(
                    span,
                    "unsure_check",
                    format!("{} may change something, and check isn't in the exported game", self.short_text(function)),
                ),
                Effect::Changes => self.error(span, "check can't change anything"),
            }
        }
    }

    /// What calling a function does, looking into Ember's own ones.
    fn effect(&self, file: usize, function: &Value, depth: usize) -> Effect {
        const DEEPEST: usize = 5;
        match self.notes[file].uses.get(&function.id) {
            Some(Use::Type(_) | Use::Special("find" | "find_all" | "cast_ray" | "range")) => Effect::None,
            Some(Use::Special(name)) if super::linq::NAMES.contains(name) => Effect::None,
            Some(Use::Global(name)) => {
                if name.starts_with("print") || name.starts_with("rand") {
                    Effect::Changes
                } else {
                    Effect::None
                }
            }
            Some(Use::ValueMember) => {
                let ValueKind::Member { target, name, .. } = &function.kind else { return Effect::Unsure };
                let changes = matches!(self.notes[file].ty(target.id), Type::List(_) | Type::Dictionary(_))
                    && CHANGES_LIST.contains(&name.text.as_str());
                if changes || name.text == "emit" || name.text == "connect" { Effect::Changes } else { Effect::None }
            }
            Some(Use::Member { member, state }) => {
                let MemberKind::Function(info) = &member.kind else { return Effect::Unsure };
                let Some(owner) = member.owner else { return Effect::Unsure };
                let Some(class) = self.world.script(owner).filter(|c| c.language == world::Language::Ember) else {
                    return if info.is_const {
                        Effect::None
                    } else if self.world.script(owner).is_none() {
                        Effect::Changes
                    } else {
                        Effect::Unsure
                    };
                };
                if depth > DEEPEST {
                    return Effect::Unsure;
                }
                let Some(body) = self.written_function(owner, state.as_deref(), &member.name).and_then(|f| f.body.as_ref()) else {
                    return Effect::Unsure;
                };
                self.effect_of_body(class.file, body, depth)
            }
            _ => Effect::Unsure,
        }
    }

    fn effect_of_body(&self, file: usize, body: &Body, depth: usize) -> Effect {
        let mut own = Vec::new();
        let mut effect = Effect::None;
        walk::body(body, &mut |part| {
            match part {
                Part::Statement(s) => match &s.kind {
                    StatementKind::Variable(v) => own.push(v.name.text.clone()),
                    StatementKind::Assign { target, .. } | StatementKind::Step { target, .. } => {
                        if !flow::written(target).is_some_and(|w| own.contains(&w)) {
                            effect = Effect::Changes;
                        }
                    }
                    StatementKind::Go(_) | StatementKind::After { .. } | StatementKind::Every { .. } => effect = Effect::Changes,
                    StatementKind::Tween(_) | StatementKind::Cooldown { .. } => effect = Effect::Changes,
                    _ => {}
                },
                Part::Value(Value { kind: ValueKind::Call { function, .. }, .. }) => {
                    effect = effect.max(self.effect(file, function, depth + 1));
                }
                Part::Value(_) => {}
            }
            true
        });
        effect
    }

    fn written_function(&self, class: ClassId, state: Option<&str>, name: &str) -> Option<&'p Function> {
        self.world.written_members(class, state).into_iter().find_map(|m| match &m.kind {
            crate::ast::MemberKind::Function(f) if f.name.text == name => Some(f),
            _ => None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, PartialOrd, Eq, Ord)]
enum Effect {
    None,
    Unsure,
    Changes,
}

/// Whether a loop can be left, or at least lets the game go on.
fn has_way_out(body: &Statement) -> bool {
    let mut found = false;
    walk::statement(body, &mut |part| {
        found |= match part {
            Part::Statement(s) => {
                matches!(s.kind, StatementKind::Break | StatementKind::Return(_) | StatementKind::ReturnAfter(_) | StatementKind::Go(_))
            }
            Part::Value(v) => matches!(v.kind, ValueKind::Await(_) | ValueKind::AwaitTween(_)),
        };
        !walk::runs_later(part)
    });
    found
}
