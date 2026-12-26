//! Finds the type of every value.

use super::flow::Fact;
use super::notes::Use;
use super::world::MemberKind;
use super::{Checker, Limit, flow};
use crate::ast::*;
use crate::source::{Span, closest};
use crate::types::{Signature, Type};
use std::sync::Arc;

impl Checker<'_, '_> {
    /// Checks a value and gives its type. `expected` helps `[]`, small functions and nodes to find theirs.
    pub(super) fn value(&mut self, value: &Value, expected: Option<&Type>) -> Type {
        let ty = self.value_kind(value, expected);
        self.note().types[value.id as usize] = ty.clone();
        ty
    }

    fn value_kind(&mut self, value: &Value, expected: Option<&Type>) -> Type {
        let inside_int = std::mem::take(&mut self.inside_int);
        match &value.kind {
            ValueKind::Int(_) => Type::Int,
            ValueKind::Float(_) | ValueKind::Seconds(_) | ValueKind::Degrees(_) => Type::Float,
            ValueKind::Text(_) => Type::Text,
            ValueKind::Bool(_) => Type::Bool,
            ValueKind::Null => Type::Null,
            ValueKind::Missing => Type::Unknown,
            ValueKind::Filled(pieces) => {
                for piece in pieces {
                    if let FilledPiece::Value { value, format } = piece {
                        self.piece(value, format.as_deref());
                    }
                }
                Type::Text
            }
            ValueKind::This => {
                if self.function.is_static {
                    self.error(value.span, "a static function has no this");
                }
                self.class.map_or(Type::Unknown, Type::Class)
            }
            ValueKind::Base => {
                self.error(value.span, "base is only for calling a function of the parent class");
                Type::Unknown
            }
            ValueKind::Name(name) => {
                let ty = self.name(value, name);
                self.with_fact(value, ty)
            }
            ValueKind::Node { path, unique } => self.node(value.span, path, *unique, expected, false),
            ValueKind::Member { target, name, safe } => {
                let ty = self.member(value, target, name, *safe);
                self.with_fact(value, ty)
            }
            ValueKind::Call { function, arguments } => self.call(value, function, arguments, expected),
            ValueKind::Index { target, index } => self.index(target, index),
            ValueKind::Prefix { operator: Operator::Not, .. } | ValueKind::Is { .. } => {
                let (yes, no) = self.condition_kind(value);
                self.flow = yes.join(no);
                Type::Bool
            }
            ValueKind::Prefix { operator, value: inner } => self.prefix(*operator, inner),
            ValueKind::Binary { operator, left, right } => {
                if matches!(operator, Operator::And | Operator::Or | Operator::Equal | Operator::NotEqual) {
                    let (yes, no) = self.condition_kind(value);
                    self.flow = yes.join(no);
                    return Type::Bool;
                }
                self.binary(value, *operator, left, right, inside_int)
            }
            ValueKind::In { item, list, .. } => self.contains(item, list),
            ValueKind::As { value: inner, ty } => self.convert(inner, ty),
            ValueKind::Choice { condition, yes, no } => self.choice(value, condition, yes, no, expected),
            ValueKind::Fallback { value: first, otherwise } => self.fallback(first, otherwise, expected),
            ValueKind::Await(inner) => self.wait_for(value, inner),
            ValueKind::AwaitTween(tween) => {
                self.check_can_wait(value.span);
                self.tween(tween, value.span);
                self.flow.age();
                Type::Void
            }
            ValueKind::List(items) => self.list(items, expected),
            ValueKind::Dictionary(pairs) => self.dictionary(pairs, expected),
            ValueKind::New { ty, arguments, fields } => self.new_object(value, ty, arguments, fields),
            ValueKind::Lambda { parameters, types, body } => self.lambda(parameters, types, body, expected),
            ValueKind::Switch { value: subject, arms } => self.switch_value(value, subject, arms, expected),
            ValueKind::Group(inner) => {
                self.inside_int = inside_int;
                self.value(inner, expected)
            }
        }
    }

    /// `{score:000}`: only numbers can have a format.
    fn piece(&mut self, value: &Value, format: Option<&str>) {
        let ty = self.something(value);
        let Some(format) = format else { return };
        let good = format.split('.').count() <= 2 && !format.is_empty() && format.chars().all(|c| c == '0' || c == '.');
        if !good {
            self.error(value.span, "a format looks like 00 or 0.00");
        } else if !ty.is_number() && !ty.is_unknown() {
            self.error(value.span, format!("only a number can have a format, this is {}", self.world.a(&ty)));
        }
    }

    /// How a variable or field is known in `Flow`. `None` for what can't be remembered.
    pub(super) fn path(&mut self, value: &Value) -> Option<String> {
        match &value.kind {
            ValueKind::Group(inner) => self.path(inner),
            ValueKind::This => Some("this".into()),
            ValueKind::Name(name) => match self.note().uses.get(&value.id)?.clone() {
                Use::Local(id) => Some(id.to_string()),
                Use::Member { state, .. } => Some(format!("this.{}{name}", state.map(|s| s + ":").unwrap_or_default())),
                Use::Autoload(name) => Some(format!("@{name}")),
                _ => None,
            },
            ValueKind::Member { target, name, safe: false } => {
                matches!(self.note().uses.get(&value.id)?, Use::Member { member, .. } if matches!(member.kind, MemberKind::Field(_)))
                    .then_some(())?;
                Some(format!("{}.{}", self.path(target)?, name.text))
            }
            _ => None,
        }
    }

    /// The type of a variable or field, with what checks told about it.
    fn with_fact(&mut self, value: &Value, declared: Type) -> Type {
        let Some(path) = self.path(value) else { return declared };
        if self.asked == Some(value.id) && self.flow.facts.get(&path).is_some_and(|f| f.is_old) {
            // `target?.hit()` looks for itself whether it's still there.
            return declared;
        }
        let Some(fact) = self.flow.facts.get_mut(&path) else { return declared };
        let was_old = std::mem::replace(&mut fact.is_old, false);
        let known = fact.ty.clone();
        if was_old && declared != known && (known.class().is_some() || declared.is_nullable()) {
            self.warn(value.span, "may_be_gone", format!("{} may be gone by now", self.short_text(value)));
        }
        self.note().narrowed.insert(value.id, declared);
        known
    }

    /// Remembers what a check told about a value.
    pub(super) fn learn(&mut self, flow: &mut flow::Flow, value: &Value, ty: Type) {
        if let (Some(path), Some(written)) = (self.path(value.inner()), flow::written(value.inner())) {
            flow.facts.insert(path, Fact { ty, is_old: false, written });
        }
    }

    fn name(&mut self, value: &Value, name: &str) -> Type {
        let depth = self.function.depth;
        if let Some(variable) = self.variable(name) {
            variable.is_used = true;
            variable.is_captured |= variable.depth < depth;
            let (id, ty) = (variable.id, variable.ty.clone());
            self.note().uses.insert(value.id, Use::Local(id));
            if self.flow.unset.contains(&id) {
                self.error(value.span, format!("{name} has no value yet"));
                self.flow.unset.remove(&id);
            }
            return ty;
        }
        if let Some(ty) = self.state_member(value, name) {
            return ty;
        }
        if let Some(class) = self.class {
            if name == "state" && !self.world.state_names(class).is_empty() {
                self.note().uses.insert(value.id, Use::CurrentState);
                return Type::Value("state");
            }
            if let Some(member) = self.world.member(class, name) {
                // A class of the project wins over a constant or enum of Godot with that name, not over your own fields.
                self.used.insert((member.owner.unwrap_or(class), name.to_string()));
                if self.function.is_static && !member.is_static {
                    self.error(value.span, format!("a static function can't use {name}, which each object has its own of"));
                }
                return self.use_member(value, member, None);
            }
            if self.world.state_names(class).contains(&name) {
                self.note().uses.insert(value.id, Use::State(name.to_string()));
                return Type::Value("state");
            }
        }
        if let Some(ty) = self.world.autoloads.get(name).cloned() {
            self.note().uses.insert(value.id, Use::Autoload(name.to_string()));
            return ty;
        }
        if let Some(class) = self.world.godot.singletons.get(name) {
            self.note().uses.insert(value.id, Use::Singleton(name.to_string()));
            return Type::Class(*class);
        }
        if let Some(ty) = self.world.type_named(name, self.place()) {
            self.check_visible(&ty, value.span);
            self.note().uses.insert(value.id, Use::Type(ty.clone()));
            return Type::Name(Arc::new(ty));
        }
        if let Some(member) = self.world.godot.globals.get(name) {
            let member = super::world::from_godot(name, None, member);
            self.note().uses.insert(value.id, Use::Global(name.to_string()));
            return self.member_type(&member);
        }
        self.unknown_name(value.span, name);
        Type::Unknown
    }

    /// A variable or function of the state this code is written in.
    fn state_member(&mut self, value: &Value, name: &str) -> Option<Type> {
        let class = self.class?;
        if let Some(state) = self.state.clone() {
            let found = self.world.state(class, &state).into_iter().find_map(|(_, s)| s.members.get(name)).cloned();
            if let Some(member) = found {
                self.used.insert((member.owner.unwrap_or(class), format!("{state}.{name}")));
                return Some(self.use_member(value, member, Some(state)));
            }
        }
        if self.world.member(class, name).is_some() {
            return None;
        }
        let states = self.world.state_names(class);
        let owner = states.iter().find(|s| self.world.state(class, s).iter().any(|(_, s)| s.members.contains_key(name)))?.to_string();
        self.error(value.span, format!("{name} only exists in {owner}"));
        Some(Type::Unknown)
    }

    fn unknown_name(&mut self, span: Span, name: &str) {
        let habit = match name {
            "self" => Some("this"),
            "super" => Some("base"),
            "pass" => Some("{ }"),
            "assert" => Some("check"),
            "len" => Some(".size()"),
            "str" => Some("$\"{value}\""),
            "yield" => Some("await"),
            "Mathf" | "Math" => Some("the function alone, like sin(x)"),
            "Debug" | "Console" | "GD" => Some("print(...)"),
            "Random" => Some("randi_range(1, 6) or randf_range(0.0, 1.0)"),
            "elif" => Some("else if"),
            "try" | "throw" => Some("check or an if: a mistake never stops the game"),
            _ => None,
        };
        if let Some(habit) = habit {
            return self.error(span, format!("use {habit}"));
        }
        let mut known: Vec<String> = self.scopes.iter().flat_map(|s| s.keys().cloned()).collect();
        known.extend(self.class.map(|c| self.world.member_names(c)).unwrap_or_default());
        known.extend(self.world.class_names().map(|n| n.to_string()));
        known.extend(self.world.autoloads.keys().cloned());
        known.extend(self.world.godot.globals.keys().map(|k| k.to_string()));
        known.extend(self.world.godot.values.keys().map(|k| k.to_string()));
        let hint = closest(name, known.iter().map(|k| k.as_str())).map(|k| format!(", did you mean {k}?")).unwrap_or_default();
        self.error(span, format!("there is no \"{name}\" here{hint}"));
    }

    fn convert(&mut self, inner: &Value, written: &TypeRef) -> Type {
        let from = self.value(inner, None);
        let to = self.resolve(written);
        self.check_can_be(inner, &from, &to, written.span);
        to.nullable()
    }

    /// For `is` and `as`: says so when it can never be.
    pub(super) fn check_can_be(&mut self, value: &Value, from: &Type, to: &Type, span: Span) {
        let solid = from.solid();
        if self.fit(&solid, to) == super::fit::Fit::No && self.fit(to, &solid) == super::fit::Fit::No {
            self.error(span, format!("{} is {}, it can never be {}", self.short_text(value), self.world.a(from), self.world.a(to)));
        }
    }

    fn choice(&mut self, value: &Value, condition: &Value, yes: &Value, no: &Value, expected: Option<&Type>) -> Type {
        let (when_yes, when_no) = self.condition(condition);
        self.flow = when_yes;
        let a = self.value(yes, expected);
        let after_yes = std::mem::replace(&mut self.flow, when_no);
        let b = self.value(no, expected);
        let after_no = std::mem::take(&mut self.flow);
        self.flow = after_yes.join(after_no);
        self.agree(value.span, [(yes, a), (no, b)], expected)
    }

    /// The one type of the parts of a choice.
    fn agree<'v>(&mut self, span: Span, parts: impl IntoIterator<Item = (&'v Value, Type)>, expected: Option<&Type>) -> Type {
        let parts: Vec<(&Value, Type)> = parts.into_iter().collect();
        let mut all = parts.iter().map(|p| p.1.clone());
        let first = all.next().unwrap_or(Type::Unknown);
        let found = all.try_fold(first, |a, b| self.shared(&a, &b).ok_or((a, b)));
        let ty = match (found, expected) {
            (Ok(ty), _) => ty,
            // A place that takes anything, or a parent of both.
            (Err(_), Some(to)) if parts.iter().all(|p| self.fit(&p.1, to) == super::fit::Fit::Yes) => to.clone(),
            (Err((a, b)), _) => {
                self.error(span, format!("one side is {}, the other is {}", self.world.a(&a), self.world.a(&b)));
                Type::Unknown
            }
        };
        for (value, _) in parts {
            self.note().fits.insert(value.id, ty.clone());
        }
        ty
    }

    fn fallback(&mut self, first: &Value, otherwise: &Value, expected: Option<&Type>) -> Type {
        let nullable = expected.map(|t| t.clone().nullable());
        let a = self.value(first, nullable.as_ref());
        if !a.is_nullable() && !a.is_unknown() {
            let can_be_destroyed = a.class().is_some_and(|c| self.world.can_be_destroyed(c));
            if !can_be_destroyed && !self.may_be_empty(first) {
                self.warn(first.span, "always_true", format!("{} is never null", self.short_text(first)));
            }
        }
        // `a?.b ?? c`: the skip is what the ?? answers.
        let solid = a.solid();
        let before = self.flow.clone();
        let b = self.value(otherwise, Some(&solid));
        self.flow = before.join(std::mem::take(&mut self.flow));
        if solid == Type::Variant || solid == Type::Null {
            return if solid == Type::Null { b } else { Type::Variant };
        }
        let Some(ty) = self.shared(&solid, &b) else {
            self.must_fit(otherwise, &b, &solid, "");
            return solid;
        };
        let inner = if b.is_nullable() { ty.clone().nullable() } else { ty.solid() };
        self.note().fits.insert(otherwise.id, inner.clone());
        inner
    }

    pub(super) fn check_can_wait(&mut self, span: Span) {
        let place = match self.function.limit {
            Limit::Exit => "exit",
            Limit::Getter => "get",
            Limit::Setter => "set",
            Limit::Constructor => "a constructor",
            Limit::Linq => "a function inside LINQ",
            Limit::Field => "the value of a field",
            Limit::None => {
                self.warn_every_frame(span, "await");
                return;
            }
        };
        self.error(span, format!("{place} can't use await"));
    }

    /// A resource that the engine holds, such as `environment.sky`: it can be empty, though its type doesn't say so.
    pub(super) fn may_be_empty(&self, value: &Value) -> bool {
        let Some(Use::Member { member, .. }) = self.notes[self.file].uses.get(&value.inner().id) else { return false };
        matches!(self.member_type(member), Type::Class(_)) && member.owner.is_none_or(|owner| self.world.script(owner).is_none())
    }

    /// Only for a line right in the function: one inside an `if` waits for its moment. A body behind `=>` has one scope less.
    pub(super) fn warn_every_frame(&mut self, span: Span, word: &str) {
        if self.function.is_every_frame && self.function.depth == 0 && self.scopes.len() <= 2 {
            let name = self.function.name.clone();
            self.warn(span, "every_frame", format!("{name}() runs every frame, so this {word} starts again each time"));
        }
    }

    fn wait_for(&mut self, value: &Value, inner: &Value) -> Type {
        self.check_can_wait(value.span);
        let is_call = matches!(inner.inner().kind, ValueKind::Call { .. });
        // Not a plain statement: `await` looks at what the function gives.
        let statement = self.is_statement.take();
        self.awaited = Some(inner.inner().id);
        let ty = self.value(inner, None);
        self.is_statement = statement;
        self.flow.age();
        match ty {
            Type::Signal(parameters) => match parameters.as_slice() {
                [] => Type::Void,
                [one] => one.clone(),
                _ => Type::list(Type::Variant),
            },
            Type::Float | Type::Int if !is_call => {
                if matches!(inner.inner().kind, ValueKind::Int(_) | ValueKind::Float(_)) {
                    self.error(inner.span, format!("write {}s", self.text(inner.inner().span)));
                }
                self.note().fits.insert(inner.id, Type::Float);
                Type::Void
            }
            _ if is_call || ty.is_unknown() => ty,
            _ => {
                self.error(inner.span, format!("await needs a time, a signal or a function, this is {}", self.world.a(&ty)));
                Type::Unknown
            }
        }
    }

    fn list(&mut self, items: &[Value], expected: Option<&Type>) -> Type {
        let expected = expected.map(|t| t.solid());
        let wanted = match expected {
            // Plain, as the dictionary below.
            Some(Type::Variant) => Some(Type::Variant),
            _ => expected.as_ref().and_then(super::fit::list_item).filter(|t| !t.is_unknown()),
        };
        if let Some(item) = wanted {
            for value in items {
                self.give(value, &item, "");
            }
            return Type::list(item);
        }
        let types: Vec<Type> = items.iter().map(|v| self.value(v, None)).collect();
        let shared = types.iter().skip(1).try_fold(types.first().cloned(), |a, b| self.shared(&a?, b).map(Some)).flatten();
        let item = match shared {
            Some(ty) if !matches!(ty, Type::Name(_)) => ty,
            _ => Type::Variant,
        };
        for value in items {
            self.note().fits.insert(value.id, item.clone());
        }
        Type::list(item)
    }

    fn dictionary(&mut self, pairs: &[(Value, Value)], expected: Option<&Type>) -> Type {
        // For something without a type it is a plain one, as in GDScript: the script it goes to may add anything.
        let wanted = match expected.map(|t| t.solid()) {
            Some(Type::Dictionary(pair)) => Some(pair),
            Some(Type::Variant) => Some(Arc::new((Type::Variant, Type::Variant))),
            _ => None,
        };
        if let Some(pair) = wanted {
            for (key, value) in pairs {
                self.give(key, &pair.0, "the key");
                self.give(value, &pair.1, "");
            }
            return Type::Dictionary(pair);
        }
        let types: Vec<(Type, Type)> = pairs.iter().map(|(k, v)| (self.value(k, None), self.value(v, None))).collect();
        let shared = |list: Vec<Type>| {
            let first = list.first().cloned();
            list.iter().skip(1).try_fold(first, |a, b| self.shared(&a?, b).map(Some)).flatten().unwrap_or(Type::Variant)
        };
        let key = shared(types.iter().map(|t| t.0.clone()).collect());
        let item = shared(types.iter().map(|t| t.1.clone()).collect());
        for (k, v) in pairs {
            self.note().fits.insert(k.id, key.clone());
            self.note().fits.insert(v.id, item.clone());
        }
        Type::dictionary(key, item)
    }

    fn new_object(&mut self, value: &Value, written: &TypeRef, arguments: &[Argument], fields: &[(Name, Value)]) -> Type {
        let ty = self.resolve(written);
        let Type::Class(class) = ty else {
            if !ty.is_unknown() {
                let name = self.text(written.span).to_string();
                self.error(value.span, format!("{name} needs no new"));
            }
            arguments.iter().for_each(|a| _ = self.value(&a.value, None));
            return ty;
        };
        let name = self.world.class_name(class).to_string();
        let mut parameters: Option<Arc<[crate::godot::Parameter]>> = None;
        match self.world.script(class) {
            Some(script) if script.is_interface => self.error(value.span, format!("{name} is an interface: create a class that has it")),
            Some(script) if script.is_abstract => self.error(value.span, format!("{name} is abstract")),
            Some(_) => parameters = self.world.line(class).find_map(|c| self.world.script(c).and_then(|c| c.constructor.clone())),
            None if !self.world.godot.class(class).can_create => self.error(value.span, format!("{name} can't be created")),
            None => {}
        }
        let parameters = parameters.unwrap_or_else(|| Arc::new([]));
        self.arguments(value, &name, &parameters, false, arguments);
        for (field, given) in fields {
            let member = self.world.member(class, &field.text);
            let Some(member) = member else {
                self.error(field.span, format!("{name} has no field \"{}\"", field.text));
                self.value(given, None);
                continue;
            };
            self.check_access(&member, field.span);
            self.used.insert((member.owner.unwrap_or(class), field.text.clone()));
            self.filled.insert((member.owner.unwrap_or(class), field.text.clone()));
            match &member.kind {
                MemberKind::Field(f) if f.is_readonly => self.error(field.span, format!("{} is readonly", field.text)),
                MemberKind::Field(f) => {
                    let to = if f.is_godot && f.ty.class().is_some() { f.ty.clone().nullable() } else { f.ty.clone() };
                    _ = self.give(given, &to, &field.text);
                }
                _ => self.error(field.span, format!("{} isn't a field", field.text)),
            }
        }
        ty
    }

    fn lambda(&mut self, parameters: &[(Id, Name)], written: &[Option<TypeRef>], body: &Body, expected: Option<&Type>) -> Type {
        let wanted = match expected.map(|t| t.solid()) {
            Some(Type::Function(signature)) => Some(signature),
            _ => None,
        };
        if let Some(wanted) = wanted.as_ref().filter(|w| parameters.len() > w.parameters.len()) {
            let message = match wanted.parameters.len() {
                0 => format!("{} is one too many: nothing is sent", parameters[0].1.text),
                n => format!("{} is one too many: only {n} {} sent", parameters[n].1.text, if n == 1 { "value is" } else { "values are" }),
            };
            self.error(parameters[wanted.parameters.len()].1.span, message);
        }
        let mut types = Vec::new();
        for (i, written) in written.iter().enumerate() {
            let sent = wanted.as_ref().and_then(|w| w.parameters.get(i)).cloned();
            types.push(match (written, sent) {
                (Some(written), Some(sent)) if sent != Type::Variant => {
                    self.error(written.span, format!("the type is known already: write only {}", parameters[i].1.text));
                    sent
                }
                (Some(written), _) => self.resolve(written),
                (None, sent) => sent.unwrap_or(Type::Variant),
            });
        }
        let gives = wanted.as_ref().map(|w| w.gives.clone()).filter(|g| !g.is_unknown());
        let ty = self.later(|c| {
            let before = (std::mem::take(&mut c.function.gives), c.function.found.take(), c.function.is_every_frame);
            c.function.is_every_frame = false;
            c.function.gives = gives.clone().filter(|g| *g != Type::Void);
            c.function.found = gives.is_none().then(Vec::new);
            let gives = c.in_scope(|c| {
                for ((id, name), ty) in parameters.iter().zip(&types) {
                    c.declare(name, *id, ty.clone());
                    if let Some(variable) = c.variable(&name.text) {
                        variable.may_be_unused = true;
                    }
                }
                c.lambda_body(body, gives.as_ref())
            });
            (c.function.gives, c.function.found, c.function.is_every_frame) = before;
            gives
        });
        Type::Function(Arc::new(Signature { needed: types.len(), parameters: types, gives: ty }))
    }

    /// Gives what the small function gives back.
    fn lambda_body(&mut self, body: &Body, wanted: Option<&Type>) -> Type {
        if let Body::Line(line) = body
            && let StatementKind::Value(value) = &line.kind
        {
            return match wanted {
                Some(Type::Void) => {
                    self.statement(line);
                    Type::Void
                }
                Some(wanted) => {
                    self.give(value, wanted, "");
                    wanted.clone()
                }
                None => self.value(value, None),
            };
        }
        self.body(body);
        if let (Some(wanted), false) = (wanted.filter(|w| **w != Type::Void), self.flow.ended) {
            let span = match body {
                Body::Block(block) => block.span,
                Body::Line(line) => line.span,
            };
            self.error(span, format!("this must give {} on every path", self.world.a(wanted)));
        }
        if let Some(wanted) = wanted {
            return wanted.clone();
        }
        let found = self.function.found.take().unwrap_or_default();
        let first = found.first().cloned().unwrap_or(Type::Void);
        found.iter().skip(1).try_fold(first, |a, b| self.shared(&a, b)).unwrap_or(Type::Variant)
    }

    fn switch_value(&mut self, value: &Value, subject: &Value, arms: &[(Vec<Value>, Value)], expected: Option<&Type>) -> Type {
        let ty = self.value(subject, None);
        let patterns: Vec<&[Value]> = arms.iter().map(|a| a.0.as_slice()).collect();
        self.patterns(value.span, &ty, &patterns, true);
        let before = self.flow.clone();
        let mut after: Option<flow::Flow> = None;
        let mut parts = Vec::new();
        for (_, given) in arms {
            self.flow = before.clone();
            parts.push((given, self.value(given, expected)));
            let ended = std::mem::take(&mut self.flow);
            after = Some(match after {
                Some(flow) => flow.join(ended),
                None => ended,
            });
        }
        self.flow = after.unwrap_or(before);
        if parts.is_empty() {
            return Type::Unknown;
        }
        self.agree(value.span, parts, expected)
    }

    /// Checks what stands before the `=>` of each arm, and that nothing is forgotten.
    pub(super) fn patterns(&mut self, span: Span, subject: &Type, arms: &[&[Value]], gives_value: bool) {
        let mut covered: Vec<String> = Vec::new();
        for pattern in arms.iter().flat_map(|a| a.iter()) {
            let ty = self.value(pattern, Some(subject));
            self.check_comparable(pattern.span, subject, &ty);
            let text = self.text(pattern.span).to_string();
            let key = match (&pattern.kind, subject.solid()) {
                (ValueKind::Member { name, .. }, Type::Enum(_)) => name.text.clone(),
                _ => text.clone(),
            };
            if covered.contains(&key) {
                self.error(pattern.span, format!("{text} is already above"));
            }
            covered.push(key);
        }
        if arms.iter().any(|a| a.is_empty()) {
            return;
        }
        if let Type::Enum(id) = subject.solid() {
            let e = self.world.enumeration(id);
            let missing: Vec<String> = e.values.iter().filter(|v| !covered.contains(v)).map(|v| format!("{}.{v}", e.name)).collect();
            if !missing.is_empty() {
                self.error(
                    Span { end: span.start + "switch".len() as u32, ..span },
                    format!("switch doesn't cover {}", missing.join(", ")),
                );
            }
        } else if *subject == Type::Bool && covered.len() == 2 {
        } else if gives_value && !subject.is_unknown() {
            self.error(Span { end: span.start + "switch".len() as u32, ..span }, "switch needs a default here");
        }
    }
}
