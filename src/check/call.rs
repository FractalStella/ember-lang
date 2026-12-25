//! Calls: functions, signals, conversions like `int(x)`, and the functions Ember adds.

use super::fit::{Fit, is_bare_type};
use super::notes::Use;
use super::world::{self, MemberKind};
use super::{Checker, flow, linq};
use crate::ast::*;
use crate::godot::{LeftOut, Parameter};
use crate::source::{Problem, Span};
use crate::types::{Signature, Type};
use std::sync::Arc;

/// Godot takes and gives anything here, but it always gives back what was put in.
const SAME_TYPE: &[&str] = &["abs", "ceil", "clamp", "floor", "lerp", "max", "min", "round", "sign", "snapped", "wrap"];

/// Functions Ember adds, unless the class has one with that name.
const ADDED: &[&str] = &["find", "find_all", "cast_ray", "next_frame", "next_physics_frame", "load", "preload", "range"];

impl Checker<'_, '_> {
    pub(super) fn call(&mut self, value: &Value, function: &Value, arguments: &[Argument], expected: Option<&Type>) -> Type {
        let is_statement = self.is_statement.take() == Some(value.id);
        let is_awaited = self.awaited.take() == Some(value.id);
        if let ValueKind::Name(name) = &function.kind {
            let own = self.variable(name).is_some() || self.class.is_some_and(|c| self.world.member(c, name).is_some());
            if let Some(special) = ADDED.iter().find(|a| *a == name).filter(|_| !own) {
                self.note().uses.insert(function.id, Use::Special(special));
                return self.added(value, special, arguments, expected);
            }
        }
        self.called = Some(function.id);
        let ty = self.value(function, None);
        let used = self.note().uses.get(&function.id).cloned();
        if let (Some(Use::Special(name)), ValueKind::Member { target, .. }) = (&used, &function.kind)
            && linq::NAMES.contains(name)
        {
            let result = self.linq(value, target, name, arguments);
            if is_statement {
                self.warn(value.span, "ignored_value", format!("{name} gives a new list and leaves the old one alone"));
            }
            return result;
        }
        if let (Some(Use::ValueMember), ValueKind::Member { target, name, .. }) = (&used, &function.kind)
            && self.changes_holder(target, &name.text)
        {
            self.not_in_const(target, value.span);
        }
        let safe = super::member::chain(function) == Some(true);
        let result = match &ty {
            Type::Function(signature) => {
                self.call_function(value, function, signature, used.as_ref(), arguments, expected, is_awaited, is_statement)
            }
            Type::Name(inner) => self.make(value, function, inner, arguments),
            Type::Nullable(inner) if matches!(**inner, Type::Function(_)) => {
                self.error(function.span, format!("{} can be null", self.short_text(function)));
                Type::Unknown
            }
            Type::Signal(_) => {
                self.error(value.span, format!("write {}.emit(...)", self.text(function.span)));
                Type::Void
            }
            Type::Value("Callable") => {
                self.any_arguments(arguments);
                Type::Variant
            }
            _ => {
                self.any_arguments(arguments);
                if !ty.is_unknown() {
                    self.error(function.span, format!("{} is {}, not a function", self.short_text(function), self.world.a(&ty)));
                }
                Type::Unknown
            }
        };
        if safe && result != Type::Void { result.nullable() } else { result }
    }

    /// Whether a function of a list or dictionary changes it, like `append`.
    fn changes_holder(&mut self, holder: &Value, function: &str) -> bool {
        let kind = match self.note().ty(holder.id).solid() {
            Type::List(_) => "Array",
            Type::Dictionary(_) => "Dictionary",
            _ => return false,
        };
        let known = self.world.godot.values.get(kind).and_then(|v| v.members.get(function));
        matches!(known, Some(crate::godot::Member::Function(f)) if !f.is_const)
    }

    /// A value for a place that takes anything.
    pub(super) fn something(&mut self, value: &Value) -> Type {
        let ty = self.value(value, None);
        match &ty {
            Type::Void => self.error(value.span, format!("{} gives nothing back", self.short_text(value))),
            _ if is_bare_type(&ty) => self.error(value.span, format!("{} is a type, not a value", self.short_text(value))),
            _ => {}
        }
        ty
    }

    fn any_arguments(&mut self, arguments: &[Argument]) {
        for argument in arguments {
            self.something(&argument.value);
        }
    }

    #[allow(clippy::too_many_arguments)] // Everything a call depends on.
    fn call_function(
        &mut self,
        value: &Value,
        function: &Value,
        signature: &Signature,
        used: Option<&Use>,
        arguments: &[Argument],
        expected: Option<&Type>,
        is_awaited: bool,
        is_statement: bool,
    ) -> Type {
        let name = match &function.kind {
            ValueKind::Name(name) => name.clone(),
            ValueKind::Member { name, .. } => name.text.clone(),
            _ => "this".into(),
        };
        let target = match &function.kind {
            ValueKind::Member { target, .. } => Some(&**target),
            _ => None,
        };
        if let (Some(target), Some(Use::ValueMember)) = (target, used) {
            match self.note().ty(target.id).solid() {
                Type::Signal(sent) => {
                    if let Some(result) = self.signal_call(value, target, &sent, &name, arguments) {
                        return result;
                    }
                }
                Type::Function(called) if matches!(name.as_str(), "call" | "bind") => {
                    return self.callable_call(value, &called, &name, arguments);
                }
                _ => {}
            }
        }
        let known = match used {
            Some(Use::Member { member, .. }) => match &member.kind {
                MemberKind::Function(f) => Some(f.clone()),
                _ => None,
            },
            Some(Use::Global(name)) => {
                self.world.godot.globals.get(name.as_str()).and_then(|m| match world::from_godot(name, None, m).kind {
                    MemberKind::Function(f) => Some(f),
                    _ => None,
                })
            }
            Some(Use::ValueMember) => target.and_then(|t| self.value_function(&t.clone(), &name)),
            _ => None,
        };
        let names = known.as_ref().map(|f| f.parameters.clone());
        let parameters: Arc<[Parameter]> = (signature.parameters.iter().enumerate())
            .map(|(i, ty)| Parameter {
                name: names.as_ref().and_then(|n| n.get(i)).map_or_else(|| format!("value {}", i + 1).as_str().into(), |p| p.name.clone()),
                ty: ty.clone(),
                optional: i >= signature.needed,
                default: names.as_ref().and_then(|n| n.get(i)).and_then(|p| p.default.clone()),
            })
            .collect();
        let is_global = matches!(used, Some(Use::Global(_)));
        if is_global && SAME_TYPE.contains(&name.as_str()) {
            return self.same_type(value, &name, &parameters, arguments);
        }
        let is_open = known.as_ref().is_some_and(|f| f.is_open);
        self.arguments(value, &name, &parameters, is_open, arguments);
        let waits = known.as_ref().is_some_and(|f| f.waits);
        if waits && !is_awaited && !is_statement && signature.gives != Type::Void {
            self.error(value.span, format!("{name} waits: write await"));
        }
        if is_statement {
            self.check_ignored(value, &name, known.as_deref(), &signature.gives, is_global || matches!(used, Some(Use::ValueMember)));
        }
        if let (Some(target), "queue_free" | "free") = (target, name.as_str())
            && let Some(path) = self.path(target).filter(|p| p != "this")
        {
            self.flow.destroyed.insert(path);
        }
        self.better_type(value, target, &name, signature, arguments, expected)
    }

    fn value_function(&mut self, target: &Value, name: &str) -> Option<Arc<world::Function>> {
        let ty = self.note().ty(target.id).solid();
        let godot_name = match &ty {
            Type::Text => "String",
            Type::List(_) => "Array",
            Type::Dictionary(_) => "Dictionary",
            Type::Signal(_) => "Signal",
            Type::Function(_) => "Callable",
            Type::Value(name) => name,
            _ => return None,
        };
        let member = self.world.godot.values.get(godot_name)?.members.get(name)?;
        match world::from_godot(name, None, member).kind {
            MemberKind::Function(f) => Some(f),
            _ => None,
        }
    }

    /// Where Ember knows more than Godot says.
    fn better_type(
        &mut self,
        value: &Value,
        target: Option<&Value>,
        name: &str,
        signature: &Signature,
        arguments: &[Argument],
        expected: Option<&Type>,
    ) -> Type {
        let gives = signature.gives.clone();
        let Some(target) = target else { return gives };
        let ty = self.note().ty(target.id).solid();
        match (&ty, name) {
            (Type::Dictionary(pair), "get") if arguments.len() > 1 => pair.1.clone(),
            (Type::Class(_), "duplicate") => ty,
            (Type::Class(class), "instantiate") if self.world.is_godot_kind(*class, "PackedScene") => {
                let known = self.scene_of(target).and_then(|path| self.world.scene_class(&path)).map(Type::Class);
                self.check_looked_up(value.span, known, expected, "Node")
            }
            // `get_children()` of a class that says nothing about them.
            _ => gives,
        }
    }

    /// The path of a scene, when a value is `load("...")` or a constant made with it.
    fn scene_of(&mut self, value: &Value) -> Option<String> {
        if let ValueKind::Call { function, arguments } = &value.inner().kind
            && let (ValueKind::Name(name), Some(Argument { value: Value { kind: ValueKind::Text(path), .. }, .. })) =
                (&function.kind, arguments.first())
        {
            return matches!(name.as_str(), "load" | "preload").then(|| path.clone());
        }
        let Some(Use::Member { member, .. }) = self.note().uses.get(&value.id).cloned() else { return None };
        if !matches!(member.kind, MemberKind::Constant(_)) {
            return None;
        }
        let written = self.world.written(member.owner?)?;
        written.members.iter().find_map(|m| match &m.kind {
            crate::ast::MemberKind::Field(f) if f.name.text == member.name => match &f.value.as_ref()?.kind {
                ValueKind::Call { arguments, .. } => match &arguments.first()?.value.kind {
                    ValueKind::Text(path) => Some(path.clone()),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        })
    }

    /// For nodes, scenes and files: checked against what is expected, or taken as it while playing when Ember can't look.
    fn check_looked_up(&mut self, span: Span, known: Option<Type>, expected: Option<&Type>, otherwise: &str) -> Type {
        let wanted = expected.map(|t| t.solid()).filter(|t| t.class().is_some());
        match (known, wanted) {
            (Some(known), Some(wanted)) => {
                if self.fit(&known, &wanted) == Fit::No {
                    self.error(span, format!("this is {}, not {}", self.world.a(&known), self.world.a(&wanted)));
                    return wanted;
                }
                if self.fit(&known, &wanted) == Fit::Yes { known } else { wanted }
            }
            (Some(known), None) => known,
            (None, Some(wanted)) => wanted,
            (None, None) => self.godot(otherwise),
        }
    }

    fn same_type(&mut self, value: &Value, name: &str, parameters: &[Parameter], arguments: &[Argument]) -> Type {
        self.arguments(value, name, parameters, matches!(name, "max" | "min"), arguments);
        let mut types: Vec<Type> = arguments.iter().map(|a| self.note().ty(a.value.id).clone()).collect();
        if name == "lerp" && types.len() == 3 {
            types.pop();
            types.iter_mut().filter(|t| **t == Type::Int).for_each(|t| *t = Type::Float);
        }
        for (argument, ty) in arguments.iter().zip(&types) {
            if ty.is_nullable() && *ty != Type::Variant {
                self.error(argument.value.span, format!("{} can be null", self.short_text(&argument.value)));
            }
        }
        let first = types.first().cloned().unwrap_or(Type::Unknown);
        let found = types.iter().skip(1).try_fold(first, |a, b| self.shared(&a, b));
        found.unwrap_or_else(|| {
            self.error(value.span, format!("{name} needs values of the same type"));
            Type::Unknown
        })
    }

    /// Checks the values given to a call, and notes which one fills which parameter.
    pub(super) fn arguments(&mut self, value: &Value, name: &str, parameters: &[Parameter], is_open: bool, arguments: &[Argument]) {
        let mut filled: Vec<Option<usize>> = vec![None; parameters.len()];
        let mut named = false;
        for (i, argument) in arguments.iter().enumerate() {
            let place = match &argument.name {
                Some(given) => {
                    named = true;
                    let found = parameters.iter().position(|p| *p.name == given.text);
                    if found.is_none() {
                        self.error(given.span, format!("{name} has no parameter \"{}\"", given.text));
                    }
                    found
                }
                None => {
                    if named {
                        self.error(argument.value.span, "values with a name come last");
                    }
                    if i >= parameters.len() && !is_open {
                        let count = match parameters.len() {
                            0 => "nothing".to_string(),
                            1 => "one value".to_string(),
                            n => format!("{n} values"),
                        };
                        self.error(argument.value.span, format!("{name} takes {count}"));
                    }
                    Some(i).filter(|i| *i < parameters.len())
                }
            };
            let Some(place) = place else {
                self.something(&argument.value);
                continue;
            };
            if filled[place].replace(i).is_some() {
                self.error(argument.value.span, format!("{} is given twice", parameters[place].name));
            }
            self.give(&argument.value, &parameters[place].ty, &parameters[place].name);
        }
        let missing: Vec<&str> =
            parameters.iter().zip(&filled).filter(|(p, f)| f.is_none() && !p.optional).map(|(p, _)| &*p.name).collect();
        if !missing.is_empty() {
            let span = Span { start: value.span.end.saturating_sub(1), end: value.span.end };
            let span = if value.span.text(&self.world.project.sources[self.file].text).contains('\n') { span } else { value.span };
            self.error(span, format!("{name} needs {}", missing.join(" and ")));
        }
        // Godot has no names for values, so everything before the last one has to be filled in.
        let last = filled.iter().rposition(|f| f.is_some()).unwrap_or(0);
        for (parameter, _) in parameters.iter().zip(&filled).take(last).filter(|(p, f)| f.is_none() && p.optional) {
            match &parameter.default {
                Some(LeftOut::Text(_)) => {}
                Some(LeftOut::Made(class, made)) => {
                    self.skipped_defaults.push((self.file, value.span, parameter.name.to_string(), (*class, made.clone())));
                }
                None => self.error(value.span, format!("give {} a value too", parameter.name)),
            }
        }
        self.note().arguments.insert(value.id, filled);
    }

    /// Once every default value was looked at.
    pub(super) fn check_skipped_defaults(&mut self) {
        for (file, span, name, made) in std::mem::take(&mut self.skipped_defaults) {
            if self.changing_defaults.contains(&made) {
                self.problems.add(file, Problem::error(span, format!("give {name} a value too")));
            }
        }
    }

    // Signals and functions as values

    fn signal_call(&mut self, value: &Value, target: &Value, sent: &Arc<Vec<Type>>, name: &str, arguments: &[Argument]) -> Option<Type> {
        let signal = match &target.inner().kind {
            ValueKind::Name(name) => name.clone(),
            ValueKind::Member { name, .. } => name.text.clone(),
            _ => "the signal".into(),
        };
        match name {
            "emit" => {
                let names = self.signal_parameters(target);
                let parameters: Vec<Parameter> = (sent.iter().enumerate())
                    .map(|(i, ty)| Parameter {
                        name: names.as_ref().and_then(|n| n.get(i)).map_or_else(|| "this".into(), |p| p.name.clone()),
                        ty: ty.clone(),
                        optional: false,
                        default: None,
                    })
                    .collect();
                if let Some(extra) = arguments.first().filter(|_| parameters.is_empty()) {
                    self.any_arguments(arguments);
                    self.error(extra.value.span, format!("{signal} sends nothing"));
                } else {
                    self.arguments(value, &signal, &parameters, false, arguments);
                }
                Some(Type::Void)
            }
            "connect" | "disconnect" | "is_connected" => {
                let Some(first) = arguments.first() else {
                    self.error(value.span, format!("{name} needs a function"));
                    return Some(Type::Void);
                };
                let wanted = Type::Function(Arc::new(Signature { parameters: sent.to_vec(), needed: sent.len(), gives: Type::Void }));
                let given = self.value(&first.value, Some(&wanted));
                self.connected(&first.value, &given, sent, &signal);
                for extra in &arguments[1..] {
                    self.give(&extra.value, &Type::Int, "flags");
                }
                Some(if name == "is_connected" { Type::Bool } else { Type::Void })
            }
            _ => None,
        }
    }

    fn signal_parameters(&mut self, target: &Value) -> Option<Arc<[Parameter]>> {
        match self.note().uses.get(&target.inner().id)? {
            Use::Member { member, .. } => match &member.kind {
                MemberKind::Signal(parameters) => Some(parameters.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    /// Whether a function can answer a signal. It may leave out the last values.
    fn connected(&mut self, value: &Value, given: &Type, sent: &[Type], signal: &str) {
        let Type::Function(signature) = given else {
            if !matches!(given, Type::Unknown | Type::Value("Callable")) {
                self.error(value.span, format!("connect needs a function, this is {}", self.world.a(given)));
            }
            return;
        };
        let name = self.short_text(value);
        let sends = match sent.len() {
            0 => "sends nothing".to_string(),
            1 => "sends one value".to_string(),
            n => format!("sends {n} values"),
        };
        let own_names = match self.note().uses.get(&value.id) {
            Some(Use::Member { member, .. }) => match &member.kind {
                MemberKind::Function(f) => Some(f.parameters.clone()),
                _ => None,
            },
            _ => None,
        };
        let parameter =
            |i: usize| own_names.as_ref().and_then(|n| n.get(i)).map_or_else(|| format!("value {}", i + 1), |p| p.name.to_string());
        if signature.needed > sent.len() {
            // A small function with too many names was told so already.
            if !matches!(value.kind, ValueKind::Lambda { .. }) {
                self.error(value.span, format!("{name} needs {}, but {signal} {sends}", parameter(sent.len())));
            }
            return;
        }
        for (i, (takes, sends)) in signature.parameters.iter().zip(sent).enumerate() {
            if matches!(self.fit(sends, takes), Fit::No | Fit::Null) {
                self.error(
                    value.span,
                    format!("{} of {name} is {}, but {signal} sends {}", parameter(i), self.world.a(takes), self.world.a(sends)),
                );
                return;
            }
        }
        if signature.parameters.len() < sent.len() {
            self.note().dropped.insert(value.id, sent.len() - signature.parameters.len());
        }
    }

    fn callable_call(&mut self, value: &Value, called: &Signature, name: &str, arguments: &[Argument]) -> Type {
        let parameters: Vec<Parameter> = (called.parameters.iter().enumerate())
            .map(|(i, ty)| Parameter {
                name: format!("value {}", i + 1).as_str().into(),
                ty: ty.clone(),
                optional: i >= called.needed,
                default: None,
            })
            .collect();
        if name == "call" {
            self.arguments(value, "this function", &parameters, false, arguments);
            return called.gives.clone();
        }
        // `bind` fills the last parameters.
        let Some(first) = parameters.len().checked_sub(arguments.len()) else {
            self.any_arguments(arguments);
            self.error(value.span, format!("this function takes only {}", parameters.len()));
            return Type::Unknown;
        };
        for (argument, parameter) in arguments.iter().zip(&parameters[first..]) {
            self.give(&argument.value, &parameter.ty, &parameter.name);
        }
        let left =
            Signature { parameters: called.parameters[..first].to_vec(), needed: called.needed.min(first), gives: called.gives.clone() };
        Type::Function(Arc::new(left))
    }

    fn check_ignored(&mut self, value: &Value, name: &str, known: Option<&world::Function>, gives: &Type, is_pure_place: bool) {
        let Some(function) = known else { return };
        if let Type::Enum(id) = gives {
            let e = self.world.enumeration(*id);
            if e.name == "Error" && e.is_godot {
                self.warn(value.span, "ignored_error", format!("{name} can fail, and nobody looks"));
                return;
            }
        }
        if matches!(name, "call" | "callv") {
            return; // Godot says these change nothing, but nobody knows what they run.
        }
        let is_text_function = is_pure_place && function.is_const;
        if *gives != Type::Void && (function.is_const || is_text_function) {
            self.warn(value.span, "ignored_value", format!("nobody uses what {name} gives"));
        }
    }

    // `Vector3(...)`, `int(...)`, `Kind(1)`

    fn make(&mut self, value: &Value, function: &Value, ty: &Type, arguments: &[Argument]) -> Type {
        let name = self.world.type_name(ty);
        let one = |c: &mut Self| -> Option<Type> {
            let [argument] = arguments else {
                c.any_arguments(arguments);
                c.error(value.span, format!("{name}(...) takes one value"));
                return None;
            };
            c.inside_int = *ty == Type::Int;
            let given = c.value(&argument.value, None);
            c.inside_int = false;
            Some(given)
        };
        match ty {
            Type::Class(class) => {
                self.any_arguments(arguments);
                self.error(function.span, format!("write new {}(...)", self.world.class_name(*class)));
                ty.clone()
            }
            Type::Int | Type::Float | Type::Bool => {
                let Some(given) = one(self) else { return ty.clone() };
                let good = match &given {
                    Type::Int | Type::Float | Type::Bool | Type::Enum(_) | Type::Unknown => true,
                    Type::Text => *ty != Type::Bool,
                    _ => false,
                };
                if !good {
                    let hint = if given == Type::Variant { format!(": write as {name} ?? ...") } else { String::new() };
                    self.error(value.span, format!("{} can't become {}{hint}", self.world.a(&given), self.world.a(ty)));
                }
                ty.clone()
            }
            Type::Text => {
                if one(self) == Some(Type::Void) {
                    self.error(value.span, "this gives nothing back");
                }
                Type::Text
            }
            Type::Enum(_) => {
                if let Some(given) = one(self)
                    && !matches!(given, Type::Int | Type::Unknown)
                    && given != *ty
                {
                    self.error(value.span, format!("{name}(...) takes a number, this is {}", self.world.a(&given)));
                }
                ty.clone()
            }
            Type::Value(value_name) => self.construct(value, value_name, arguments),
            _ => {
                self.any_arguments(arguments);
                ty.clone()
            }
        }
    }

    fn construct(&mut self, value: &Value, name: &'static str, arguments: &[Argument]) -> Type {
        let constructors = &self.world.godot.values[name].constructors;
        let types: Vec<Type> = arguments.iter().map(|a| self.value(&a.value, None)).collect();
        let fitting = |c: &Self| {
            constructors.iter().find(|p| p.len() == types.len() && p.iter().zip(&types).all(|(p, t)| c.fit(t, &p.ty) == Fit::Yes))
        };
        if fitting(self).is_none() {
            let same_count: Vec<_> = constructors.iter().filter(|p| p.len() == types.len()).collect();
            let mut counts: Vec<usize> = constructors.iter().map(|p| p.len()).collect();
            counts.sort_unstable();
            counts.dedup();
            let counts: Vec<String> = counts.iter().map(|c| c.to_string()).collect();
            let wrong = |c: &Self| same_count.last()?.iter().zip(&types).position(|(p, t)| c.fit(t, &p.ty) != Fit::Yes);
            match wrong(self) {
                Some(i) => {
                    let parameter = &same_count.last().expect("wrong() looked into it")[i];
                    self.must_fit(&arguments[i].value, &types[i], &parameter.ty, &parameter.name);
                }
                None => self.error(value.span, format!("{name}(...) takes {} values", counts.join(" or "))),
            }
        }
        Type::Value(name)
    }

    // What Ember adds

    fn added(&mut self, value: &Value, name: &str, arguments: &[Argument], expected: Option<&Type>) -> Type {
        let first = arguments.first().map(|a| &a.value);
        if self.function.is_static && matches!(name, "find" | "find_all" | "cast_ray") {
            self.error(value.span, format!("a static function can't use {name}"));
        }
        match name {
            "find" | "find_all" => {
                self.need_node(value.span, name);
                let ty = match first.map(|f| self.value(f, None)) {
                    Some(Type::Name(ty)) if arguments.len() == 1 && ty.class().is_some() => (*ty).clone(),
                    Some(Type::Unknown) => Type::Unknown,
                    _ => {
                        self.error(value.span, format!("{name} needs a class, like {name}(Enemy)"));
                        return Type::Unknown;
                    }
                };
                if let Some(class) = ty.class() {
                    let is_interface = self.world.script(class).is_some_and(|c| c.is_interface);
                    if !is_interface && !self.world.is_godot_kind(class, "Node") {
                        self.error(value.span, format!("{} isn't a node, so it's never in the scene", self.world.class_name(class)));
                    }
                    let is_listed = self.language(class) == Some(world::Language::Ember);
                    if !is_listed && self.function.is_every_frame {
                        let message = format!("{name}({}) looks at every node, each frame", self.world.class_name(class));
                        self.warn(value.span, "slow_find", message);
                    }
                }
                if name == "find" { ty.nullable() } else { Type::list(ty) }
            }
            "cast_ray" => self.cast_ray(value, arguments),
            "next_frame" | "next_physics_frame" => {
                if !arguments.is_empty() {
                    self.error(value.span, format!("{name} takes nothing"));
                }
                Type::Signal(Arc::new(Vec::new()))
            }
            "range" => {
                if arguments.is_empty() || arguments.len() > 3 {
                    self.error(value.span, "range takes one to three values: range(5, 10)");
                }
                arguments.iter().for_each(|a| _ = self.give(&a.value, &Type::Int, "a limit of range"));
                Type::list(Type::Int)
            }
            _ => {
                let Some(path) = first else {
                    self.error(value.span, format!("{name} needs a path, like {name}(\"res://bullet.tscn\")"));
                    return Type::Unknown;
                };
                self.give(path, &Type::Text, "path");
                let ValueKind::Text(text) = &path.kind else {
                    if name == "preload" {
                        self.error(path.span, "preload needs a path written out, use load");
                    }
                    return self.godot("Resource");
                };
                let known = self.file_type(path.span, text);
                self.check_looked_up(value.span, known, expected, "Resource")
            }
        }
    }

    fn cast_ray(&mut self, value: &Value, arguments: &[Argument]) -> Type {
        let is_2d = arguments.first().is_some_and(|a| self.value(&a.value, None) == Type::Value("Vector2"));
        let vector = Type::Value(if is_2d { "Vector2" } else { "Vector3" });
        self.need_node(value.span, "cast_ray");
        let parameter =
            |name: &str, ty: Type, optional| Parameter { name: name.into(), ty, optional, default: Some(LeftOut::Text("".into())) };
        let parameters = [
            parameter("from", vector.clone(), false),
            parameter("to", vector, false),
            parameter("ignore", Type::Variant, true),
            parameter("mask", Type::Int, true),
            parameter("areas", Type::Bool, true),
        ];
        self.arguments(value, "cast_ray", &parameters, false, arguments);
        let name = if is_2d { "RayHit2D" } else { "RayHit3D" };
        self.world.class_named(name, self.file).map_or(Type::Unknown, Type::Class).nullable()
    }

    /// What a file of the project holds, by looking at it.
    fn file_type(&mut self, span: Span, path: &str) -> Option<Type> {
        let project = self.world.project;
        if !path.starts_with("res://") {
            return None;
        }
        if !project.files.contains(path) {
            self.error(span, format!("the file {path} doesn't exist"));
            return None;
        }
        if let Some((class, script)) = project.resources.get(path) {
            let script = script.as_ref().and_then(|s| self.world.by_path.get(s)).copied();
            return script.or_else(|| self.world.godot_class(class)).map(Type::Class);
        }
        if project.scenes.contains_key(path) {
            self.loaded_scenes.push((path.to_string(), self.file, span));
        }
        let class = match path.rsplit('.').next().unwrap_or("") {
            "tscn" | "scn" | "glb" | "gltf" | "blend" | "fbx" => "PackedScene",
            "wav" => "AudioStreamWAV",
            "ogg" => "AudioStreamOggVorbis",
            "mp3" => "AudioStreamMP3",
            "png" | "jpg" | "jpeg" | "webp" | "svg" | "bmp" | "tga" => "Texture2D",
            "ttf" | "otf" | "woff" | "woff2" => "FontFile",
            "gdshader" => "Shader",
            "gd" | "ember" => "GDScript",
            _ => return None,
        };
        Some(self.godot(class))
    }

    // Used by `tween`, `stays` and the time words

    /// A time in seconds: a number with a unit, or a variable.
    pub(super) fn time(&mut self, value: &Value) {
        self.give(value, &Type::Float, "a time");
        if flow::constant(value).is_some_and(|t| t < 0.0) {
            self.error(value.span, "a time can't be less than 0");
        }
    }
}
