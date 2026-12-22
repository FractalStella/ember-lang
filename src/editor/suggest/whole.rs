//! Functions written out in full: `override`s, and those that Godot calls.

use super::{FIRST, Item, Kind};
use crate::ast::Access;
use crate::check::world::{Function, Member, MemberKind, from_godot};
use crate::editor::View;
use crate::editor::hover::{gives_name, parameter_list};
use crate::editor::names::Thing;
use crate::editor::place::Place;
use crate::lexer::{Kind as Token, is_name_part};
use crate::parser::RESERVED;
use crate::types::{ClassId, Type};

impl View<'_, '_> {
    /// Everything a class or state could still write. What stands on the line already isn't written again.
    pub(super) fn whole_functions(&self, file: usize, place: &Place) -> Vec<Item> {
        let Some(class) = place.class else { return Vec::new() };
        let indent = self.indent_at(file, place.word.start);
        let (has_override, ty) = self.written_before(file, place);
        let has_brackets = self.source(file).text[place.word.end as usize..].trim_start_matches(is_name_part).starts_with('(');
        // The head without the type, when that is there.
        let rest = |head: &str, function: &Function| {
            let written = if ty.is_empty() { 0 } else { gives_name(self.world(), &function.gives).len() };
            head[written..].trim_start().to_string()
        };
        let write = |head: &str, body: &str| {
            if has_brackets { head.split('(').next().unwrap_or(head).to_string() } else { format!("{head} {body}") }
        };
        let fits = |function: &Function| ty.is_empty() || gives_name(self.world(), &function.gives).replace(' ', "") == ty.replace(' ', "");
        let mut items = Vec::new();
        for (member, needs_override) in self.to_override(class, place.state.as_deref()) {
            let MemberKind::Function(function) = &member.kind else { continue };
            if !fits(function) || (has_override && !needs_override) {
                continue;
            }
            let head = rest(&self.head(&member.name, function), function);
            let body =
                if function.is_abstract { self.empty_body(function, &indent) } else { self.call_base(&member.name, function, &indent) };
            let word = if needs_override && !has_override { "override " } else { "" };
            let mut item =
                Item::new(&head, Kind::Whole, format!("from {}", member.owner.map_or("", |o| self.world().class_name(o))), FIRST);
            item.doc =
                member.owner.map(|owner| self.doc(&Thing::Member { owner, state: None, name: member.name.clone() })).unwrap_or_default();
            items.push(item.writes(format!("{word}{}", write(&head, &body))).found_by(&member.name));
        }
        if !has_override {
            for (name, function) in self.callbacks(class, place.state.as_deref()) {
                if !fits(&function) {
                    continue;
                }
                let head = rest(&self.head(&name, &function), &function);
                let text = write(&head, &self.empty_body(&function, &indent));
                items.push(Item::new(&head, Kind::Whole, "Godot calls it", FIRST).writes(text).found_by(&name));
            }
        }
        if place.state.is_none() && ty.is_empty() {
            for state in self.states_to_override(class) {
                let text = format!("{}state {state} {{\n{indent}    \n{indent}}}", if has_override { "" } else { "override " });
                items.push(Item::new(format!("state {state}"), Kind::Whole, "state", FIRST + 1).writes(text).found_by(&state));
            }
        }
        items
    }

    /// Whether `override` stands before the cursor, and the type behind it: `override int go`
    fn written_before(&self, file: usize, place: &Place) -> (bool, String) {
        let mut start = place.tokens.len();
        while !place.starts && start > 0 {
            start -= 1;
            if place.tokens[start].first {
                break;
            }
        }
        let has_override =
            place.word_before(0) == "override" || place.tokens.get(start).is_some_and(|t| t.kind == Token::Word("override".into()));
        let ty = &place.tokens[(start + usize::from(has_override)).min(place.tokens.len())..];
        let written = ty.first().zip(ty.last()).map(|(a, b)| a.span.to(b.span).text(&self.source(file).text));
        (has_override, written.unwrap_or_default().to_string())
    }

    fn empty_body(&self, function: &Function, indent: &str) -> String {
        match function.gives {
            Type::Void => "{ }".into(),
            _ => format!("{{\n{indent}    return {};\n{indent}}}", self.starting_value(&function.gives)),
        }
    }

    fn head(&self, name: &str, function: &Function) -> String {
        let world = self.world();
        format!("{} {name}({})", gives_name(world, &function.gives), parameter_list(world, &function.parameters))
    }

    fn call_base(&self, name: &str, function: &Function, indent: &str) -> String {
        let given: Vec<&str> = function.parameters.iter().map(|p| &*p.name).collect();
        let word = if function.gives == Type::Void { "" } else { "return " };
        let wait = if function.waits { "await " } else { "" };
        format!("{{\n{indent}    {word}{wait}base.{name}({});\n{indent}}}", given.join(", "))
    }

    /// The functions of the classes and interfaces above that this class doesn't have yet, and whether they need the word.
    pub fn to_override(&self, class: ClassId, state: Option<&str>) -> Vec<(Member, bool)> {
        let world = self.world();
        let Some(own) = world.script(class) else { return Vec::new() };
        let mut out: Vec<(Member, bool)> = Vec::new();
        if let Some(state) = state {
            let states = world.state(class, state);
            let written = |name: &str| states.iter().any(|(c, s)| *c == class && s.members.contains_key(name));
            for member in states.iter().filter(|(c, _)| *c != class).flat_map(|(_, s)| s.members.values()) {
                if !written(&member.name) && !out.iter().any(|(m, _)| m.name == member.name) {
                    out.push((member.clone(), false));
                }
            }
            return out;
        }
        for owner in self.above(class).into_iter().skip(1) {
            let Some(script) = world.script(owner) else { continue };
            for member in script.members.values() {
                let MemberKind::Function(function) = &member.kind else { continue };
                let is_open = !member.is_static && member.access != Access::Private && !function.only_in_states;
                let is_new = !own.members.contains_key(&member.name) && !out.iter().any(|(m, _)| m.name == member.name);
                if is_open && is_new {
                    out.push((member.clone(), !script.is_interface));
                }
            }
        }
        out.sort_by(|a, b| a.0.name.cmp(&b.0.name));
        out
    }

    /// The functions Godot would call, that this class or state doesn't have yet.
    fn callbacks(&self, class: ClassId, state: Option<&str>) -> Vec<(String, Function)> {
        let world = self.world();
        let written = |name: &str| match state {
            Some(state) => world.state(class, state).iter().any(|(_, s)| s.members.contains_key(name)),
            None => world.member(class, name).is_some_and(|m| m.owner.is_some_and(|o| world.script(o).is_some())),
        };
        let mut out = Vec::new();
        let parents = world.parent_godot_class(class).into_iter().flat_map(|g| world.godot.lines(g));
        for owner in parents {
            for (engine_name, member) in world.godot.members(owner) {
                let plain = engine_name.trim_start_matches('_');
                let names = [plain, engine_name];
                let Some(name) = names.into_iter().find(|n| world.godot.callback(owner, n).is_some_and(|(e, _)| e == *engine_name)) else {
                    continue;
                };
                let made = from_godot(engine_name, Some(owner), member);
                let MemberKind::Function(function) = made.kind else { continue };
                // `ready()` can't be in a state.
                if !written(name) && !(state.is_some() && name == "ready") {
                    out.push((name.to_string(), (*function).clone()));
                }
            }
        }
        if state.is_some() {
            let own = ["enter", "exit"].into_iter().filter(|n| !written(n));
            out.extend(own.map(|n| (n.to_string(), Function::empty())));
        }
        out
    }

    fn states_to_override(&self, class: ClassId) -> Vec<String> {
        let world = self.world();
        let own = world.script(class).map(|c| c.states.as_slice()).unwrap_or_default();
        let all = world.state_names(class).into_iter().filter(|n| !own.iter().any(|s| s.name == *n));
        all.map(|n| n.to_string()).collect()
    }

    // `when`

    /// The signals of this class, and what has signals of its own.
    pub(super) fn when_sources(&self, place: &Place) -> Vec<Item> {
        let Some(class) = place.class else { return Vec::new() };
        let mut items = Vec::new();
        for (member, order) in self.members_of(class, Some(class)) {
            let is_object = matches!(&member.kind, MemberKind::Field(f) if f.ty.class().is_some());
            if is_object || matches!(member.kind, MemberKind::Signal(_)) {
                items.push(self.member_item(&member, order));
            }
        }
        let file = self.world().script(class).map_or(0, |c| c.file);
        self.write_when(file, place, &Type::Class(class), &mut items);
        let autoloads = self.world().autoloads.keys();
        items.extend(autoloads.map(|name| Item::new(name, Kind::Class, "autoload", FIRST + 2)));
        items
    }

    /// Writes the names between the brackets and the body behind each signal, unless something follows already.
    pub(super) fn write_when(&self, file: usize, place: &Place, target: &Type, items: &mut [Item]) {
        let after = self.source(file).text[place.word.end as usize..].split('\n').next().unwrap_or("");
        let has_body = after.trim_start().starts_with(['(', '{', '=']);
        let Some(class) = target.class().filter(|_| !has_body) else { return };
        for item in items.iter_mut().filter(|i| i.kind == Kind::Signal) {
            let Some(Member { kind: MemberKind::Signal(parameters), .. }) = self.world().member(class, &item.label) else { continue };
            let names: Vec<String> = parameters.iter().map(|p| free_name(&p.name)).collect();
            let brackets = if names.is_empty() { String::new() } else { format!("({})", names.join(", ")) };
            item.text = format!("{}{brackets} {{ }}", item.label);
        }
    }
}

/// `class` can't be the name of a variable, `class_` can.
fn free_name(name: &str) -> String {
    if RESERVED.contains(&name) { format!("{name}_") } else { name.to_string() }
}
