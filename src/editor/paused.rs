//! What a paused game looks like in Ember: the lines it can pause on, the calls that led there and the variables. Godot's
//! debugger only knows the code the compiler made, with functions like `__Chase_enter`.

use super::names::Thing;
use super::{View, each_value};
use crate::ast::{self, Member, MemberKind, State, Statement, StatementKind, Value, ValueKind};
use crate::check;
use crate::check::world::MemberKind as Kind;
use crate::emit;
use crate::source::{Lines, Span};
use crate::types::{ClassId, EnumId, Type};
use crate::walk::{self, Part};

/// A call as the debugger gives it.
pub struct Frame {
    pub path: String,
    pub line: u32,
    pub function: String,
}

/// A variable as it is shown. `raw` is the debugger's name for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub raw: String,
    pub name: String,
    /// The type as it is written in Ember.
    pub ty: String,
    /// The name of a number: the state or enum value it stands for.
    pub value: Option<String>,
    /// The value is in this field of what the debugger has: small functions share the variable.
    pub inside: Option<&'static str>,
}

/// The variables of a function, a state or the object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: String,
    pub variables: Vec<Shown>,
}

/// What is written around a line.
#[derive(Clone, Copy)]
struct Around<'a> {
    id: ClassId,
    class: &'a ast::Class,
    state: Option<&'a State>,
    member: Option<&'a Member>,
}

impl<'p> View<'_, 'p> {
    /// The lines that do something, so the game can pause there.
    pub fn lines_to_pause(&self, file: usize) -> Vec<u32> {
        let mut out = Vec::new();
        for (_, class) in self.classes(file) {
            class.members.iter().for_each(|m| steps(m, false, &mut |span| out.push(self.source(file).lines.line(span.start))));
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Where a breakpoint on a line goes: the first line of the same function that does something.
    pub fn breakpoint(&self, file: usize, line: u32) -> Option<u32> {
        let member = self.around(file, line)?.member?;
        let last = self.source(file).lines.line(member.span.end.saturating_sub(1));
        self.lines_to_pause(file).into_iter().find(|l| *l >= line && *l <= last)
    }

    /// The functions that Godot calls by itself, with the line of each.
    pub fn callback_lines(&self, file: usize) -> Vec<(u32, String)> {
        let mut out = Vec::new();
        for (id, class) in self.classes(file) {
            let states = class.members.iter().filter_map(|m| if let MemberKind::State(s) = &m.kind { Some(s) } else { None });
            let groups = states.map(|s| (Some(s.name.text.as_str()), &s.members)).chain([(None, &class.members)]);
            for (state, members) in groups {
                for member in members {
                    let MemberKind::Function(function) = &member.kind else { continue };
                    let known = self.member(id, state, &function.name.text).map(|m| m.kind);
                    if let Some(Kind::Function(known)) = known
                        && let Some(callback) = &known.callback
                    {
                        out.push((self.source(file).lines.line(function.name.span.start), callback.clone()));
                    }
                }
            }
        }
        out.sort();
        out
    }

    /// The calls as they are called in Ember. `None` for those the user didn't write.
    pub fn calls(&self, frames: &[Frame]) -> Vec<Option<String>> {
        frames.iter().map(|frame| self.call(frame)).collect()
    }

    fn call(&self, frame: &Frame) -> Option<String> {
        if frame.path.ends_with("/ember/runtime.gd") {
            return None;
        }
        let Some(file) = self.file(&frame.path) else { return Some(frame.function.clone()) };
        let source = self.source(file);
        let around = self.around(file, frame.line)?;
        // Code that picks the version of a state, or changes the state, is on the line of the class.
        let class_line = source.lines.line(around.class.name.span.start);
        if frame.line == class_line && source.lines.line(around.class.span.end) != class_line {
            return None;
        }
        let of_state = |name: &str| around.state.map_or(name.to_string(), |s| format!("{}.{name}", s.name.text));
        let member = around.member?;
        if frame.function == "<anonymous lambda>" {
            return Some(small_function(member, &source.lines, frame.line, &source.text));
        }
        match &member.kind {
            MemberKind::Function(f) => Some(of_state(&f.name.text)),
            MemberKind::Constructor { .. } => Some(format!("new {}", around.class.name.text)),
            MemberKind::Field(f) if frame.function.ends_with("_setter") => Some(of_state(&format!("set {}", f.name.text))),
            MemberKind::Field(f) if frame.function.ends_with("_getter") => Some(of_state(&format!("get {}", f.name.text))),
            MemberKind::Field(f) => Some(of_state(&f.name.text)),
            _ => None,
        }
    }

    /// The variables of a call, grouped. Each comes with the text of its value, when that is known.
    pub fn variables(&self, frame: &Frame, given: &[(String, String)]) -> Vec<Group> {
        let plain = |raw: &str| Shown { raw: raw.into(), name: raw.into(), ty: String::new(), value: None, inside: None };
        let Some((file, around)) = self.file(&frame.path).and_then(|f| Some((f, self.around(f, frame.line)?))) else {
            let all = given.iter().map(|(raw, _)| plain(raw)).collect();
            return vec![Group { title: frame.function.clone(), variables: all }];
        };
        let number = |name: &str| given.iter().find(|(n, _)| n == name).and_then(|(_, v)| v.parse::<usize>().ok());
        let states = self.world().state_names(around.id);
        let state = number("state").and_then(|n| states.get(n.checked_sub(1)?).copied());
        let mut groups = [Vec::new(), Vec::new(), Vec::new()];
        for (raw, value) in given {
            let shown = |ty: &Type, name: &str| {
                let value = if let Type::Enum(id) = ty.solid() { self.value_name(id, value) } else { None };
                Shown { name: name.into(), ty: self.world().type_name(ty), value, ..plain(raw) }
            };
            if raw == "state" && !states.is_empty() {
                let name = state.map_or("none yet", |s| s).to_string();
                groups[2].push(Shown { value: Some(name), ty: "state".into(), ..plain(raw) });
            } else if let Some((ty, is_shared)) = self.local(file, frame.line, around, raw) {
                let name = raw.strip_suffix('_').filter(|r| self.local_named(file, frame.line, around, raw).is_none() && !r.is_empty());
                groups[0].push(Shown { inside: is_shared.then_some("v"), ..shown(&ty, name.unwrap_or(raw)) });
            } else if let Some(state) = state
                && let Some(name) = raw.strip_prefix(&format!("__{state}_"))
                && let Some(Kind::Field(field)) = self.member(around.id, Some(state), name).map(|m| m.kind)
            {
                groups[1].push(shown(&field.ty, name));
            } else if let Some(Kind::Field(field)) = self.member(around.id, None, raw).map(|m| m.kind) {
                groups[2].push(shown(&field.ty, raw));
            } else if raw == "self" {
                groups[0].push(Shown { name: "this".into(), ty: around.class.name.text.clone(), ..plain(raw) });
            }
        }
        let call = self.call(frame).unwrap_or_default();
        let titles = [call, format!("state {}", state.unwrap_or_default()), around.class.name.text.clone()];
        let all = titles.into_iter().zip(groups).map(|(title, variables)| Group { title, variables });
        all.filter(|g| !g.variables.is_empty()).collect()
    }

    /// What the debugger has to work out for a value written in Ember, as if it stood just before the line of a call. Or why
    /// that can't be: a mistake in it, or something that takes more than one step.
    pub fn evaluate(&self, frame: &Frame, text: &str) -> Result<String, String> {
        // In a script that isn't Ember it's written as that language has it.
        let Some(file) = self.file(&frame.path) else { return Ok(text.to_string()) };
        let text = text.trim().trim_end_matches(';');
        let source = self.source(file);
        let around = self.around(file, frame.line).filter(|a| a.member.is_some()).ok_or("the game isn't paused in a function")?;
        let mut here = None;
        walk::member(around.member.expect("checked above"), &mut |part| {
            if let Part::Statement(s) = part
                && !matches!(s.kind, StatementKind::Block(_))
                && source.lines.line(s.span.start) <= frame.line
                && frame.line <= source.lines.line(s.span.end)
            {
                here = Some(s.span);
            }
            true
        });
        let here = here.ok_or("the game isn't paused on a line that does something")?;
        // The one line of a function, like `=> health -= 1`, makes place for it. Elsewhere it goes before.
        let (before, after) = (&source.text[..here.start as usize], &source.text[here.start as usize..]);
        let is_alone = before.trim_end().ends_with("=>");
        let rest = if is_alone { &source.text[here.end as usize..] } else { after };
        let (open, close) = if is_alone { ("print(", ")") } else { ("print(", "); ") };
        let start = here.start + open.len() as u32;
        let span = Span { start, end: start + text.len() as u32 };
        let mut project = self.world().project.clone();
        project.add(frame.path.trim_start_matches("res://"), format!("{before}{open}{text}{close}{rest}"));
        let checked = check::check(&project, self.world().godot);
        let problems = checked.problems.files[file].iter();
        if let Some(wrong) = problems.filter(|p| p.is_error()).find(|p| p.span.start <= span.end && span.start <= p.span.end) {
            return Err(wrong.message.clone());
        }
        let mut value = None;
        each_value(&project.sources[file], &mut |v| {
            if v.span == span {
                value = value.or(Some(v));
            }
        });
        let value = value.ok_or("this isn't one value")?;
        let state = around.state.map(|s| s.name.text.as_str());
        emit::value(&checked, file, around.id, state, value).ok_or_else(|| "this takes more than one step: ask for a part of it".into())
    }

    /// The type of a local variable, and whether small functions share it. The compiler adds a `_` to some names.
    fn local(&self, file: usize, line: u32, around: Around, raw: &str) -> Option<(Type, bool)> {
        let own = self.local_named(file, line, around, raw);
        let id = own.or_else(|| self.local_named(file, line, around, raw.strip_suffix('_')?))?;
        self.checked.notes[file].locals.get(&id).map(|l| (l.ty.clone(), l.is_shared))
    }

    /// The last variable with this name before the end of a line, in the same function.
    fn local_named(&self, file: usize, line: u32, around: Around, name: &str) -> Option<ast::Id> {
        let source = self.source(file);
        let member = around.member?.span;
        let end = source.lines.start(line + 1).unwrap_or(member.end);
        let known = self.names(file).iter().filter(|n| n.is_definition && n.span.start >= member.start && n.span.start < end);
        let locals = known.filter_map(|n| if let Thing::Local(_, id) = n.thing { Some((n.span, id)) } else { None });
        locals.filter(|(span, _)| span.text(&source.text) == name).last().map(|(_, id)| id)
    }

    /// The name of an enum's value, where its number can be told from the code.
    fn value_name(&self, id: EnumId, value: &str) -> Option<String> {
        let wanted: i64 = value.parse().ok()?;
        let info = self.world().enumeration(id);
        // Two classes can have an enum of the same name.
        let written = match info.owner {
            Some(class) => inner_enums(self.world().written(class)?).find(|e| e.name.text == info.name),
            None => self.world().project.sources.iter().flat_map(|s| own_enums(&s.parsed.file)).find(|e| e.name.text == info.name),
        };
        let mut next = Some(0);
        for (name, value) in &written?.values {
            next = match value.as_ref().map(number) {
                Some(known) => known,
                None => next,
            };
            if next == Some(wanted) {
                return Some(name.text.clone());
            }
            next = next.map(|n| n + 1);
        }
        None
    }

    fn classes(&self, file: usize) -> impl Iterator<Item = (ClassId, &'p ast::Class)> {
        let world = self.world();
        let own = world.scripts().filter(move |(_, c)| c.file == file).map(|(id, _)| id);
        own.filter_map(move |id| world.written(id).map(|class| (id, class)))
    }

    fn around(&self, file: usize, line: u32) -> Option<Around<'p>> {
        let lines = &self.source(file).lines;
        let has = |span: Span| lines.line(span.start) <= line && line <= lines.line(span.end.saturating_sub(1).max(span.start));
        // The main class goes on until the end of its file, the small ones are in it.
        let (id, class) = self.classes(file).filter(|(_, c)| has(c.span)).min_by_key(|(_, c)| c.span.end - c.span.start)?;
        let mut around = Around { id, class, state: None, member: class.members.iter().find(|m| has(m.span)) };
        if let Some(MemberKind::State(state)) = around.member.map(|m| &m.kind) {
            around = Around { state: Some(state), member: state.members.iter().find(|m| has(m.span)), ..around };
        }
        Some(around)
    }
}

/// Every place in a member where stepping stops.
fn steps(member: &Member, in_state: bool, add: &mut dyn FnMut(Span)) {
    let mut start = None;
    match &member.kind {
        MemberKind::State(state) => return state.members.iter().for_each(|m| steps(m, true, add)),
        // A state gives each of its variables a value again.
        MemberKind::Field(f) if !member.modifiers.is_const && f.get.is_none() && (f.value.is_some() || in_state) => add(member.span),
        MemberKind::Constructor { function, base: Some(_) } => add(function.name.span),
        // Getting it going is no step, only what it does.
        MemberKind::Timed(statement) => start = Some(statement.span),
        _ => {}
    }
    walk::member(member, &mut |part| {
        if let Part::Statement(s) = part
            && !matches!(s.kind, StatementKind::Missing | StatementKind::Block(_))
            && Some(s.span) != start
        {
            add(s.span);
        }
        true
    });
}

/// What to call a function without a name: by the innermost thing on this line that makes one.
fn small_function(member: &Member, lines: &Lines, line: u32, text: &str) -> String {
    let has = |span: Span| lines.line(span.start) <= line && line <= lines.line(span.end.saturating_sub(1));
    let written = |from: u32, to: u32| Span { start: from, end: to }.text(text).trim().to_string();
    let mut name = match &member.kind {
        MemberKind::When(when) => written(member.span.start, when.source.span.end),
        _ => "small function".to_string(),
    };
    walk::member(member, &mut |part| {
        match part {
            Part::Statement(Statement { kind: StatementKind::After { time, .. } | StatementKind::Every { time, .. }, span }) => {
                if has(*span) {
                    name = written(span.start, time.span.end);
                }
            }
            Part::Value(Value { kind: ValueKind::Lambda { parameters, .. }, span, .. }) if has(*span) => {
                let names: Vec<&str> = parameters.iter().map(|(_, n)| n.text.as_str()).collect();
                name = format!("({}) =>", names.join(", "));
            }
            _ => {}
        }
        true
    });
    name
}

fn inner_enums(class: &ast::Class) -> impl Iterator<Item = &ast::Enum> {
    class.members.iter().filter_map(|m| if let MemberKind::Enum(e) = &m.kind { Some(e) } else { None })
}

/// Those that stand in a file by themselves, outside any class.
fn own_enums(file: &ast::File) -> impl Iterator<Item = &ast::Enum> {
    file.small.iter().filter_map(|s| if let ast::Small::Enum(e) = s { Some(e) } else { None })
}

/// A whole number written in the code.
fn number(value: &Value) -> Option<i64> {
    match &value.inner().kind {
        ValueKind::Int(n) => i64::try_from(*n).ok(),
        _ => None,
    }
}
