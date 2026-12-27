//! Statements.

use super::class::raw_flag;
use super::value::{stable, unstable};
use super::{Around, Leave, Maker, gdc};
use crate::ast::*;
use crate::check::notes::Use;
use crate::check::world::MemberKind;
use crate::check::{flow, waits};
use crate::types::Type;
use crate::walk::{self, Part};
use std::collections::HashSet;

impl Maker<'_, '_> {
    pub(super) fn body(&mut self, body: &Body) {
        match body {
            Body::Block(block) => self.block(block),
            Body::Line(line) => match (&line.kind, &self.leave) {
                (StatementKind::Value(value), Leave::Value(_)) => {
                    self.at(line.span);
                    let code = self.fitted(value);
                    self.push(format!("return {}", code.text));
                }
                _ => self.statement(line),
            },
        }
    }

    /// Makes sure that a function that gives something does so on every path: GDScript doesn't see that a `switch` over an
    /// enum always takes one of its arms.
    pub(super) fn close(&mut self) {
        let is_closed = self.out.last().is_some_and(|l| l.indent == self.indent && l.text.starts_with("return"));
        if !is_closed && self.leave != Leave::Nothing {
            let leaving = self.leaving();
            self.push(leaving);
        }
    }

    fn block(&mut self, block: &Block) {
        for statement in &block.statements {
            if matches!(statement.kind, StatementKind::Block(_)) {
                // GDScript has no blocks of their own, and two of them can use the same names.
                self.quietly_at(statement.span);
                self.push("if true:");
                self.body_lines(|m| m.statement(statement));
            } else {
                self.statement(statement);
            }
        }
    }

    /// `target?.health = 5` does nothing without a target.
    fn change_if_there(&mut self, statement: &Statement, link: &Value) {
        let ty = self.ty(link.id).clone();
        let code = self.value(link);
        let code = self.stable(code, ty.clone());
        let there = self.is_there(&code.text, &ty);
        self.known.insert(link.id, code);
        self.push(format!("if {there}:"));
        self.body_lines(|m| m.statement(statement));
    }

    pub(super) fn statement(&mut self, statement: &Statement) {
        self.at(statement.span);
        if let StatementKind::Assign { target, .. } | StatementKind::Step { target, .. } = &statement.kind
            && let Some(link) = self.safe_link(target)
        {
            return self.change_if_there(statement, link);
        }
        match &statement.kind {
            StatementKind::Block(block) => self.block(block),
            StatementKind::Variable(variable) => self.variable(variable),
            StatementKind::If { condition, then, otherwise } => {
                let code = self.value(condition);
                self.if_statement("if", &code.text, then, otherwise.as_deref());
            }
            StatementKind::While { condition, body } => self.while_loop(condition, body),
            StatementKind::For { variables, list, body } => self.for_loop(variables, list, body),
            StatementKind::Switch { value, arms } => self.switch(value, arms),
            StatementKind::Return(value) => self.return_statement(value.as_ref()),
            StatementKind::ReturnAfter(after) => {
                self.statement(after);
                let leaving = self.leaving();
                self.push(leaving);
            }
            StatementKind::Break => match self.around.last() {
                Some(Around::Every) => self.push("return true"),
                _ => self.push("break"),
            },
            StatementKind::Continue => {
                if let Some(Around::Switch(again)) = self.around.last().cloned() {
                    self.push(format!("{again} = true"));
                    self.push("break");
                } else {
                    self.push("continue");
                }
            }
            StatementKind::Go(name) => {
                let number = self.state_number(self.class, &name.text);
                self.push(format!("__go({number})"));
                let leaving = self.leaving();
                self.push(leaving);
            }
            StatementKind::After { time, body } => {
                let time = self.fitted(time);
                let needs = self.needs(body);
                let in_state = self.in_state();
                let work = self.function_text(&[], Leave::Nothing, |m| {
                    m.quietly(|m| m.watch(waits::statement(body)));
                    m.statement(body);
                });
                self.push(format!("__clock.after({}, {in_state}, {needs}, {work})", time.text));
            }
            StatementKind::Every { time, body } => {
                let time = self.fitted(time);
                let needs = self.needs(body);
                let in_state = self.in_state();
                let line = self.line_name("every");
                let work = self.function_text(&[], Leave::Every, |m| {
                    m.quietly(|m| m.watch(waits::statement(body)));
                    m.statement(body);
                });
                self.push(format!("__clock.every({line}, {}, {in_state}, {needs}, {work})", time.text));
            }
            StatementKind::Tween(tween) => {
                let code = self.tween(tween);
                self.push(code);
            }
            StatementKind::Cooldown { time, otherwise } => {
                let time = self.fitted(time);
                let line = self.line_name("cooldown");
                self.push(format!("if not __clock.cooled({line}, {}):", time.text));
                self.deeper(|m| {
                    otherwise.iter().for_each(|o| m.statement(o));
                    let leaving = m.leaving();
                    m.push(leaving);
                });
            }
            StatementKind::Check(value) => self.check(value),
            StatementKind::Assign { target, operator, value } => self.assign(target, *operator, value),
            StatementKind::Step { target, up } => {
                let place = self.place(target, false);
                self.change_place(target, &place, if *up { Operator::Add } else { Operator::Subtract }, "1");
            }
            StatementKind::Value(value) => {
                let code = self.value(value);
                if !code.text.is_empty() {
                    self.push(code.text);
                }
            }
            StatementKind::Missing => {}
        }
    }

    /// Something that is the same each time this line runs, and different for every line of the class.
    fn line_name(&mut self, start: &str) -> String {
        let name = self.name(start);
        format!("&\"{}.{}.{name}\"", self.file, self.world.class_name(self.class))
    }

    /// Notes which visit to the state this function belongs to, when it waits.
    pub(super) fn watch(&mut self, waits: bool) {
        self.watches_state = waits && self.in_state();
        if self.watches_state {
            self.push("var __here := __clock.visit");
        }
    }

    fn return_statement(&mut self, value: Option<&Value>) {
        match (value, self.leave.clone()) {
            (Some(value), Leave::Value(_)) => {
                let code = self.fitted(value);
                self.push(format!("return {}", code.text));
            }
            (Some(value), _) => {
                // `return play("no");` in a function that gives nothing.
                let code = self.value(value);
                if !code.text.is_empty() {
                    self.push(code.text);
                }
                let leaving = self.leaving();
                self.push(leaving);
            }
            (None, _) => {
                let leaving = self.leaving();
                self.push(leaving);
            }
        }
    }

    // Variables

    fn variable(&mut self, variable: &Variable) {
        let Some(local) = self.notes.locals.get(&variable.id).cloned() else { return };
        let (name, ty) = (self.local_name(&local), local.ty.clone());
        if let Some(stays) = &variable.stays {
            let codes = self.in_order(&[&stays.low, &stays.high]);
            self.limits.insert(variable.id, (codes[0].text.clone(), codes[1].text.clone()));
        }
        let Some(value) = &variable.value else {
            if local.is_shared {
                let (boxed, start) = (self.boxed(&ty), self.start_value(&ty));
                return self.push(format!("var {name} := {boxed}.new({start})"));
            }
            let written = self.type_ref(&ty);
            return self.push(format!("var {name}: {written}"));
        };
        let mut code = if local.is_shared { self.fitted(value) } else { self.first_value(value, &ty) };
        if let Some(otherwise) = &variable.otherwise {
            // Kept apart until it's known to be there: an `int` can't hold null.
            let wanted = self.ty(value.id).clone().nullable();
            if ty.class().is_none() || local.is_shared {
                code = self.stable(unstable(code.text), if ty.class().is_some() { Type::Variant } else { wanted });
            } else {
                let written = self.type_ref(&ty);
                self.push(format!("var {name}: {written} = {}", code.text));
                code = stable(name.clone());
            }
            let there = self.is_there(&code.text, &ty);
            self.push(format!("if not {there}:"));
            self.deeper(|m| m.statement(otherwise));
            if code.text == name {
                return;
            }
        }
        let text = self.limited(variable.id, &ty, code.text);
        if local.is_shared {
            let boxed = self.boxed(&ty);
            return self.push(format!("var {name} := {boxed}.new({text})"));
        }
        let written = self.type_ref(&ty);
        self.push(format!("var {name}: {written} = {text}"));
    }

    fn limited(&self, id: Id, ty: &Type, code: String) -> String {
        let Some((low, high)) = self.limits.get(&id) else { return code };
        format!("{}({code}, {low}, {high})", if *ty == Type::Int { "clampi" } else { "clampf" })
    }

    // Giving values

    /// What stands left of the `=`. `keeps` when the value has lines of its own, that run after this was looked up.
    fn place(&mut self, target: &Value, keeps: bool) -> String {
        match &target.kind {
            ValueKind::Group(inner) => self.place(inner, keeps),
            ValueKind::Member { target: holder, name, .. } => {
                let is_object = self.ty(holder.id).class().is_some() || matches!(self.ty(holder.id), Type::Name(_));
                if matches!(holder.kind, ValueKind::This) {
                    return self.value(target).text;
                }
                if is_object {
                    let mut object = self.object(holder);
                    if keeps && !matches!(self.ty(holder.id), Type::Name(_)) {
                        object = self.stable(object, self.ty(holder.id).clone());
                    }
                    let text = match self.notes.uses.get(&target.id) {
                        Some(Use::Member { member, state }) => self.member_name(member, state.as_deref()),
                        _ => super::names::word(&name.text),
                    };
                    return format!("{}.{text}", object.text);
                }
                format!("{}.{}", self.place(holder, keeps), super::names::word(&name.text))
            }
            ValueKind::Index { target: list, index } => {
                let is_shared = matches!(self.ty(list.id).solid(), Type::List(_) | Type::Dictionary(_));
                let mut holder = if is_shared { self.value(list) } else { unstable(self.place(list, keeps)) };
                let ty = self.ty(list.id).clone();
                let mut index_code = if is_shared { self.then(&mut holder, &ty, |m| m.fitted(index)) } else { self.fitted(index) };
                if keeps {
                    let key = self.notes.fits.get(&index.id).unwrap_or(self.ty(index.id)).clone();
                    index_code = self.stable(index_code, key);
                    holder = if is_shared { self.stable(holder, ty) } else { holder };
                }
                format!("{}[{}]", holder.text, index_code.text)
            }
            _ => self.value(target).text,
        }
    }

    /// Puts code in a place.
    fn store(&mut self, target: &Value, place: &str, code: &str) {
        let mut code = code.to_string();
        if let Some(Use::Local(id)) = self.notes.uses.get(&target.inner().id) {
            code = self.limited(*id, &self.notes.locals[id].ty, code);
        }
        self.fill(target, place, "=", &code);
    }

    /// `place += code`, which looks the place up only once.
    fn change_place(&mut self, target: &Value, place: &str, operator: Operator, code: &str) {
        if matches!(self.notes.uses.get(&target.inner().id), Some(Use::Local(id)) if self.limits.contains_key(id)) {
            return self.store(target, place, &format!("({place} {} {code})", operator.text()));
        }
        self.fill(target, place, &format!("{}=", operator.text()), code);
    }

    fn fill(&mut self, target: &Value, place: &str, sign: &str, code: &str) {
        if self.is_later && self.own_field(target).is_some() {
            self.push(format!("{} = true", raw_flag(place.trim_start_matches("self."))));
        }
        self.push(format!("{place} {sign} {code}"));
    }

    fn assign(&mut self, target: &Value, operator: Option<Operator>, value: &Value) {
        let (_, lines) = self.dry(|m| m.fitted(value));
        // GDScript has no `%=` for numbers with a fraction.
        let ty = self.ty(target.id).solid();
        let is_whole = ty == Type::Int && *self.ty(value.id) == Type::Int;
        let has_no_sign = operator == Some(Operator::Remainder) && ty.is_number() && !is_whole;
        // GDScript works out the value first and then looks up the place, which the value's functions can have changed.
        let changes_place = operator.is_some() && self.runs_own_code(value);
        let is_written_twice = has_no_sign || changes_place;
        let place = self.place(target, !lines.is_empty() || changes_place || (is_written_twice && runs_something(target)));
        let code = self.fitted(value).text;
        match operator {
            None => self.store(target, &place, &code),
            Some(operator) if is_written_twice => {
                let result = self.operation(operator, &place, &code, is_whole, true);
                self.store(target, &place, &result);
            }
            Some(operator) => self.change_place(target, &place, operator, &code),
        }
    }

    /// Whether a value calls anything but Godot's global functions, which change nothing in the game.
    fn runs_own_code(&self, value: &Value) -> bool {
        let mut found = false;
        walk::value(value, &mut |part| {
            if let Part::Value(Value { kind: ValueKind::Call { function, .. }, .. }) = part {
                found |= !matches!(self.notes.uses.get(&function.id), Some(Use::Global(_)));
            }
            !found
        });
        found
    }

    /// Makes code only to see what it needs, and forgets it.
    fn dry<T>(&mut self, make: impl FnOnce(&mut Self) -> T) -> (T, Vec<super::Line>) {
        let (count, known) = (self.count, self.known.clone());
        let result = self.apart(make);
        (self.count, self.known) = (count, known);
        result
    }

    // Choices and loops

    fn if_statement(&mut self, word: &str, condition: &str, then: &Statement, otherwise: Option<&Statement>) {
        self.push(format!("{word} {condition}:"));
        self.body_lines(|m| m.statement(then));
        let Some(otherwise) = otherwise else { return };
        if let StatementKind::If { condition, then, otherwise: next } = &otherwise.kind {
            self.at(otherwise.span);
            let (_, lines) = self.dry(|m| m.value(condition));
            if lines.is_empty() {
                let code = self.value(condition);
                return self.if_statement("elif", &code.text, then, next.as_deref());
            }
        }
        self.push("else:");
        self.body_lines(|m| m.statement(otherwise));
    }

    fn in_loop(&mut self, around: Around, make: impl FnOnce(&mut Self)) {
        self.around.push(around);
        self.body_lines(make);
        self.around.pop();
    }

    fn while_loop(&mut self, condition: &Value, body: &Statement) {
        let (code, lines) = self.apart(|m| m.value(condition));
        if lines.is_empty() {
            self.push(format!("while {}:", code.text));
            return self.in_loop(Around::Loop, |m| m.statement(body));
        }
        self.push("while true:");
        self.append(lines, 1);
        self.deeper(|m| {
            m.push(format!("if not {}:", code.text));
            m.deeper(|m| m.push("break"));
        });
        self.in_loop(Around::Loop, |m| m.statement(body));
    }

    fn for_loop(&mut self, variables: &[Parameter], list: &Value, body: &Statement) {
        let Some((first, rest)) = variables.split_first() else { return };
        let list_type = self.ty(list.id).solid();
        let mut code = match &list.inner().kind {
            // The numbers one by one: no list needed.
            ValueKind::Call { function, arguments } if matches!(self.notes.uses.get(&function.id), Some(Use::Special("range"))) => {
                let codes: Vec<String> =
                    self.in_order(&arguments.iter().map(|a| &a.value).collect::<Vec<_>>()).into_iter().map(|c| c.text).collect();
                unstable(format!("range({})", codes.join(", ")))
            }
            _ => self.value(list),
        };
        if !rest.is_empty() {
            code = self.stable(code, list_type.clone());
        }
        let Some(local) = self.notes.locals.get(&first.id).cloned() else { return };
        let item = match &list_type {
            Type::Int => Type::Int,
            Type::Dictionary(pair) => pair.0.clone(),
            other => crate::check::fit::list_item(other).unwrap_or(local.ty.clone()),
        };
        let name = self.local_name(&local);
        let can_be_gone = item.class().is_some_and(|c| self.world.can_be_destroyed(c));
        let item_type = self.type_ref(&item);
        // In an export the engine passes over what was destroyed, when the loop has a written type.
        let engine_skips = self.for_export && !item.is_nullable() && item_type != "Variant";
        let needs_step = (can_be_gone && !engine_skips) || local.is_shared || item != local.ty;
        let step = if needs_step { self.name("i") } else { name.clone() };
        let written = if needs_step || item_type == "Variant" { String::new() } else { format!(": {item_type}") };
        self.push(format!("for {step}{written} in {}:", code.text));
        self.in_loop(Around::Loop, |m| {
            if needs_step {
                let mut value = step.clone();
                if can_be_gone && !item.is_nullable() {
                    m.push(format!("if not is_instance_valid({step}):"));
                    m.deeper(|m| m.push("continue"));
                } else if can_be_gone {
                    value = format!("({step} if is_instance_valid({step}) else null)");
                } else if (&item, &local.ty) == (&Type::Int, &Type::Float) {
                    value = format!("float({step})");
                }
                m.declare(&local, &value);
            }
            for second in rest {
                if let Some(local) = m.notes.locals.get(&second.id).cloned() {
                    m.declare(&local, &format!("{}[{step}]", code.text));
                }
            }
            m.statement(body);
        });
    }

    fn declare(&mut self, local: &crate::check::notes::Local, value: &str) {
        let name = self.local_name(local);
        if local.is_shared {
            let boxed = self.boxed(&local.ty);
            self.push(format!("var {name} := {boxed}.new({value})"));
        } else {
            let written = self.type_ref(&local.ty);
            self.push(format!("var {name}: {written} = {value}"));
        }
    }

    fn switch(&mut self, value: &Value, arms: &[Arm]) {
        let ty = self.ty(value.id).clone();
        let code = self.value(value);
        let subject = self.stable(code, ty.clone());
        if !arms.iter().any(|a| has_break(&a.body)) {
            return self.switch_arms((&subject.text, &ty), arms);
        }
        // `break` leaves only the switch, so it becomes a loop that runs once.
        let again = self.name("again");
        self.push(format!("var {again} := false"));
        self.push("while true:");
        self.in_loop(Around::Switch(again.clone()), |m| {
            m.switch_arms((&subject.text, &ty), arms);
            m.quietly(|m| m.push("break"));
        });
        if matches!(self.around.last(), Some(Around::Loop | Around::Switch(_))) {
            let start = self.out.len();
            self.push(format!("if {again}:"));
            let next = Statement { kind: StatementKind::Continue, span: value.span };
            self.deeper(|m| m.statement(&next));
            // The `continue` that was written has been a step already.
            self.quiet_since(start);
        }
    }

    fn switch_arms(&mut self, subject: (&str, &Type), arms: &[Arm]) {
        let mut word = "if";
        for arm in arms.iter().filter(|a| !a.patterns.is_empty()) {
            // Looking for the right arm is one step, on the line of the `switch`.
            if word != "if" {
                self.quietly_at(arm.body.span);
            }
            let question = self.is_one_of(subject, &arm.patterns);
            self.push(format!("{word} {question}:"));
            self.body_lines(|m| m.statement(&arm.body));
            word = "elif";
        }
        let Some(otherwise) = arms.iter().find(|a| a.patterns.is_empty()) else { return };
        self.push(if word == "if" { "if true:" } else { "else:" });
        self.body_lines(|m| m.statement(&otherwise.body));
    }

    // Game words

    /// The objects a delayed line uses. It's skipped when one of them is gone by then.
    fn needs(&mut self, body: &Statement) -> String {
        let mut own = HashSet::new();
        let mut used: Vec<Id> = Vec::new();
        walk::statement(body, &mut |part| {
            match part {
                Part::Statement(s) => match &s.kind {
                    StatementKind::Variable(v) => _ = own.insert(v.id),
                    StatementKind::For { variables, .. } => own.extend(variables.iter().map(|v| v.id)),
                    _ => {}
                },
                Part::Value(v) => {
                    if let ValueKind::Lambda { parameters, .. } = &v.kind {
                        own.extend(parameters.iter().map(|p| p.0));
                    }
                    if let Some(Use::Local(id)) = self.notes.uses.get(&v.id) {
                        used.push(*id);
                    }
                }
            }
            true
        });
        let mut names: Vec<String> = Vec::new();
        for id in used.into_iter().filter(|id| !own.contains(id)) {
            let local = &self.notes.locals[&id];
            // One that may be null is allowed to be gone: the code looks for itself.
            let can_go = matches!(local.ty, Type::Class(c) if self.world.can_be_destroyed(c));
            let name = self.local_name(local);
            if can_go && !local.is_shared && !names.contains(&name) {
                names.push(name);
            }
        }
        format!("[{}]", names.join(", "))
    }

    /// Starts a tween. Gives the signal that says it's done.
    pub(super) fn tween(&mut self, tween: &Tween) -> String {
        let (mut target, mut path) = (tween.target.inner(), Vec::new());
        let mut object = loop {
            let name = match self.notes.uses.get(&target.id) {
                Some(Use::Member { member, state }) => self.member_name(member, state.as_deref()).trim_start_matches(gdc::NAME).to_string(),
                _ => match &target.kind {
                    ValueKind::Member { name, .. } => name.text.clone(),
                    _ => String::new(),
                },
            };
            path.push(name);
            let ValueKind::Member { target: holder, .. } = &target.kind else { break stable("self") };
            if self.ty(holder.id).class().is_some() {
                break self.object(holder);
            }
            target = holder.inner();
        };
        path.reverse();
        let codes = self.then(&mut object, &Type::Variant, |m| m.in_order(&[&tween.to, &tween.time]));
        let with = tween.with.as_ref().map_or("linear", |w| w.text.as_str());
        let (name, ease) = match (with.strip_suffix("_in_out"), with.strip_suffix("_in")) {
            (Some(name), _) => (name, "EASE_IN_OUT"),
            (_, Some(name)) => (name, "EASE_IN"),
            _ => (with.strip_suffix("_out").unwrap_or(with), "EASE_OUT"),
        };
        format!(
            "__clock.tween({}, {}, {}, {}, Tween.TRANS_{}, Tween.{ease})",
            object.text,
            gdc::quoted(&path.join(":")),
            codes[0].text,
            codes[1].text,
            name.to_uppercase()
        )
    }

    fn check(&mut self, value: &Value) {
        if self.for_export {
            return;
        }
        let code = self.value(value);
        let mut shown: Vec<String> = Vec::new();
        let mut parts = Vec::new();
        walk::value(value, &mut |part| {
            let Part::Value(v) = part else { return true };
            let is_plain = match self.notes.uses.get(&v.id) {
                Some(Use::Local(_) | Use::CurrentState) => true,
                Some(Use::Member { member, .. }) => matches!(member.kind, MemberKind::Field(_)),
                Some(Use::ValueMember) => !matches!(self.ty(v.id), Type::Function(_)),
                _ => false,
            };
            let text = self.shown(v);
            if is_plain && flow::written(v).is_some() && !shown.contains(&text) {
                shown.push(text);
                parts.push(v);
                return false;
            }
            true
        });
        self.push(format!("if not {}:", code.text));
        let message = format!("check failed: {}", value.span.text(&self.world.project.sources[self.file].text));
        self.deeper(|m| {
            let mut text = gdc::quoted(&message);
            for (i, (part, name)) in parts.iter().zip(&shown).enumerate() {
                let code = m.value(part).text;
                let code = m.shown_name(part, &code).unwrap_or(code);
                let start = if i == 0 { "  (" } else { ", " };
                text += &format!(" + {} + str({code})", gdc::quoted(&format!("{start}{name} is ")));
            }
            if !parts.is_empty() {
                text += " + \")\"";
            }
            m.push(format!("push_error({text})"));
            m.push("breakpoint");
        });
    }
}

/// Whether a `break` in an arm belongs to the switch itself.
fn has_break(body: &Statement) -> bool {
    let mut found = false;
    walk::statement(body, &mut |part| {
        let Part::Statement(s) = part else { return false };
        found |= matches!(s.kind, StatementKind::Break);
        !walk::runs_later(part) && !matches!(s.kind, StatementKind::For { .. } | StatementKind::While { .. } | StatementKind::Switch { .. })
    });
    found
}

/// Whether looking up a place runs a function, like `next().health`: writing it twice would run it twice.
fn runs_something(target: &Value) -> bool {
    let mut found = false;
    walk::value(target, &mut |part| {
        found |= matches!(part, Part::Value(v) if matches!(v.kind, ValueKind::Call { .. }));
        !found
    });
    found
}
