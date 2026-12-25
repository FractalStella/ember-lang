//! `state` and `go`.
//!
//! The state is a number, 0 before the first `go`. Each state gets three functions: one that starts it (its variables, `when`,
//! `after` and `every`), `enter` and `exit`. A function that states have a version of becomes one that picks: the state's
//! version, or else `__own_...`, the one of the class.

use super::Maker;
use super::class::{Property, raw_flag};
use super::names::word;
use crate::ast::*;
use crate::check::flow;
use crate::check::world::{Function as Info, Language, MemberKind as Kind};
use crate::godot::LeftOut;
use crate::types::{ClassId, Type};
use std::sync::Arc;

impl<'p> Maker<'_, 'p> {
    /// Whether a class, or one it's built on, picks between versions of a function.
    pub(super) fn has_own_version(&self, id: ClassId, name: &str) -> bool {
        self.world.line(id).any(|c| self.picks(c, name))
    }

    /// Whether a class writes this function in a state that didn't have it yet.
    fn picks(&self, id: ClassId, name: &str) -> bool {
        !self.new_versions(id, name).is_empty()
    }

    /// The states in which a class is the first to write this function.
    fn new_versions(&self, id: ClassId, name: &str) -> Vec<String> {
        let world = self.world;
        let Some(class) = world.script(id).filter(|c| c.language == Language::Ember) else { return Vec::new() };
        if matches!(name, "enter" | "exit") {
            return Vec::new();
        }
        let is_function = |s: &crate::check::world::State| matches!(s.members.get(name).map(|m| &m.kind), Some(Kind::Function(_)));
        let states = class.states.iter().filter(|s| is_function(s));
        let is_new = |s: &&crate::check::world::State| !world.state(id, &s.name).iter().any(|(c, above)| *c != id && is_function(above));
        states.filter(is_new).map(|s| s.name.clone()).collect()
    }

    pub(super) fn states(&mut self, id: ClassId, written: &'p Class) {
        let world = self.world;
        let Some(class) = world.script(id).filter(|c| !c.states.is_empty()) else { return };
        self.quietly_at(written.name.span);
        let has_states = |c: ClassId| world.script(c).is_some_and(|c| !c.states.is_empty());
        let is_first = !self.has_above(id, has_states);
        let all: Vec<String> = world.state_names(id).iter().map(|s| s.to_string()).collect();
        let new: Vec<&String> = class.states.iter().filter(|s| !s.is_override).map(|s| &s.name).collect();
        for name in &new {
            // For GDScript: `zombie.state == Zombie.Dead`.
            self.push(format!("const {} := {}", word(name), self.state_number(id, name)));
        }
        if is_first {
            self.push("var state: int = 0");
            self.push("func __go(to: int) -> void:");
            self.deeper(|m| {
                m.push("if to == state or __clock.leaving:");
                m.deeper(|m| m.push("return"));
                m.push("__clock.leaving = true");
                m.push("__leave(state)");
                m.push("__clock.leave()");
                m.push("__clock.leaving = false");
                m.push("state = to");
                m.push("__enter(to)");
            });
        }
        for (function, parts) in [("__leave", &["exit"][..]), ("__enter", &["start", "enter"][..])] {
            self.push(format!("func {function}(which: int) -> void:"));
            self.body_lines(|m| {
                for name in &new {
                    m.push(format!("if which == {}:", m.state_number(id, name)));
                    m.deeper(|m| {
                        parts.iter().for_each(|p| m.push(format!("__{name}_{p}()")));
                        m.push("return");
                    });
                }
                if !is_first {
                    m.push(format!("super.{function}(which)"));
                }
            });
        }
        for member in &written.members {
            if let MemberKind::State(state) = &member.kind {
                self.state = Some(state.name.text.clone());
                self.one_state(state);
                self.state = None;
            }
        }
        let mut names: Vec<&String> = class.states.iter().flat_map(|s| s.members.keys()).filter(|n| self.picks(id, n)).collect();
        names.sort();
        names.dedup();
        for name in names {
            self.quietly_at(written.name.span);
            self.picker(id, name, &all);
        }
    }

    fn one_state(&mut self, state: &'p State) {
        let name = &state.name.text;
        let fields = |m: &'p Member| if let MemberKind::Field(f) = &m.kind { Some(f) } else { None };
        for member in &state.members {
            if let Some(field) = fields(member) {
                self.state_field(name, member, field);
            }
        }
        self.quietly_at(state.name.span);
        self.push(format!("func __{name}_start() -> void:"));
        self.function_body(&Type::Void, Vec::new(), false, |m| {
            if state.is_override {
                m.push(format!("super.__{name}_start()"));
            }
            for member in &state.members {
                let Some(field) = fields(member).filter(|f| f.get.is_none() || f.set.is_some()) else { continue };
                let Some(ty) = m.notes.locals.get(&field.id).map(|l| l.ty.clone()) else { continue };
                m.at(member.span);
                let code = match &field.value {
                    Some(value) => m.fitted(value).text,
                    None => match &ty {
                        Type::List(item) => m.typed_list("[]", item),
                        Type::Dictionary(pair) => m.typed_dictionary("{}", pair),
                        Type::Class(_) | Type::Function(_) => continue,
                        _ => m.start_value(&ty),
                    },
                };
                let field_name = format!("__{name}_{}", field.name.text);
                if field.set.is_some() {
                    m.push(format!("{} = true", raw_flag(&field_name)));
                }
                m.push(format!("{field_name} = {code}"));
            }
            for member in &state.members {
                m.start(member);
            }
        });
        for special in ["enter", "exit"] {
            let written = state.members.iter().any(|m| matches!(&m.kind, MemberKind::Function(f) if f.name.text == special));
            if !written && !state.is_override {
                self.quietly_at(state.name.span);
                self.push(format!("func __{name}_{special}() -> void:"));
                self.deeper(|m| m.push("pass"));
            }
        }
        for member in &state.members {
            let MemberKind::Function(function) = &member.kind else { continue };
            let class = self.world.script(self.class).and_then(|c| c.states.iter().find(|s| s.name == *name));
            let Some(Kind::Function(info)) = class.and_then(|s| s.members.get(&function.name.text)).map(|m| m.kind.clone()) else {
                continue;
            };
            let called = info.callback.clone().unwrap_or_else(|| function.name.text.clone());
            self.function(&format!("__{name}_{called}"), function, &info, false);
        }
    }

    fn state_field(&mut self, state: &str, member: &Member, field: &'p Field) {
        self.quietly_at(member.span);
        let Some(ty) = self.notes.locals.get(&field.id).map(|l| l.ty.clone()) else { return };
        let written = self.type_ref(&ty);
        let name = format!("__{state}_{}", field.name.text);
        let is_fixed = field.stays.iter().flat_map(|s| [&s.low, &s.high]).all(|limit| flow::constant(limit).is_some());
        // The state gives it a first value each time it starts, and that doesn't run `set`.
        let is_raw = field.set.is_some();
        if is_raw {
            self.push(format!("var {} := false", raw_flag(&name)));
        }
        let line = format!("var {name}: {written}");
        let property = Property { name, waits_for_ready: false, is_limit: false, reads_limits: !is_fixed, is_raw };
        self.property(&line, self.class, field, &ty, &property);
    }

    /// The function that picks the version of the current state, or the class's own.
    fn picker(&mut self, id: ClassId, name: &str, all: &[String]) {
        let world = self.world;
        let versions = self.new_versions(id, name);
        let state = world.script(id).and_then(|c| c.states.iter().find(|s| versions.contains(&s.name)));
        let Some(Kind::Function(info)) = state.and_then(|s| s.members.get(name)).map(|m| m.kind.clone()) else { return };
        // The class's version may have more parameters, or defaults: it decides how the function looks.
        let shared = world.member(id, name).and_then(|m| match m.kind {
            Kind::Function(f) if !f.only_in_states && m.owner.is_some_and(|o| world.script(o).is_some()) => Some(f),
            _ => None,
        });
        let info: Arc<Info> = shared.unwrap_or(info);
        let called = info.callback.clone().unwrap_or_else(|| name.to_string());
        let (parameters, given) = self.passed_on(&info, &called);
        let gives = self.type_ref(&info.gives);
        let above = world.parent(id);
        let picked_above = above.is_some_and(|p| self.has_own_version(p, name));
        let written_above = above.and_then(|p| world.member(p, name)).is_some_and(|m| {
            m.owner.is_some_and(|o| world.script(o).is_some())
                && matches!(&m.kind, Kind::Function(f) if !f.is_abstract && !f.only_in_states)
        });
        let waits = |s: &str| {
            world.state(id, s).iter().any(|(_, s)| matches!(s.members.get(name).map(|m| &m.kind), Some(Kind::Function(f)) if f.waits))
        };
        let own_waits = info.waits;
        let is_void = info.gives == Type::Void;
        let both_run = info.callback.is_some() && is_void;
        let own = if picked_above { format!("super.{}({given})", word(&called)) } else { format!("__own_{name}({given})") };
        self.push(format!("func {}({parameters}) -> {gives}:", word(&called)));
        self.deeper(|m| {
            if both_run {
                m.push(own.clone());
            }
            for state in all.iter().filter(|s| versions.contains(s)) {
                m.push(format!("if state == {}:", m.state_number(id, state)));
                m.deeper(|m| {
                    let wait = if waits(state) { "await " } else { "" };
                    let call = format!("{wait}__{state}_{called}({given})");
                    if is_void {
                        m.push(call);
                        m.push("return");
                    } else {
                        m.push(format!("return {call}"));
                    }
                });
            }
            if !both_run {
                let wait = if own_waits { "await " } else { "" };
                m.push(if is_void { format!("{wait}{own}") } else { format!("return {wait}{own}") });
            } else {
                m.push("pass");
            }
        });
        let has_own = world
            .script(id)
            .is_some_and(|c| c.members.get(name).is_some_and(|m| matches!(&m.kind, Kind::Function(f) if !f.only_in_states)));
        if picked_above || has_own {
            return;
        }
        // Nobody wrote the class's version here: it's the parent's, or nothing.
        self.push(format!("func __own_{name}({parameters}) -> {gives}:"));
        self.function_body(&info.gives, Vec::new(), false, |m| {
            if written_above {
                let start = if is_void { "" } else { "return " };
                let wait = if own_waits { "await " } else { "" };
                m.push(format!("{start}{wait}super.{}({given})", word(&called)));
            }
        });
    }

    /// The parameters of a function that only calls another, and how it passes them on.
    fn passed_on(&mut self, info: &Info, called: &str) -> (String, String) {
        let own = info.parameters.iter().enumerate().map(|(i, p)| {
            let default = match &p.default {
                Some(LeftOut::Text(text)) => format!(" = {text}"),
                Some(LeftOut::Made(_, name)) => format!(" = {name}()"),
                None if p.optional => " = null".into(),
                None => String::new(),
            };
            format!("_{i}: {}{default}", self.type_ref(&p.ty))
        });
        let mut parameters: Vec<String> = own.collect();
        let info =
            Info { callback: info.callback.is_some().then(|| called.to_string()), parameters: info.parameters.clone(), ..Info::empty() };
        parameters.extend(self.left_out(&info));
        let given: Vec<String> = (0..parameters.len()).map(|i| format!("_{i}")).collect();
        (parameters.join(", "), given.join(", "))
    }
}
