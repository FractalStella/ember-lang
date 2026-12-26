//! Writes what Forge's engine runs.
//!
//! Ember becomes GDScript text with a line mark in it (`gdc.rs` turns that into Godot's compiled format). Two versions of
//! each script are made: one to play in Forge, where Godot itself notices mistakes and `check` pauses, and one to export,
//! where Godot looks at nothing and the script has to do it itself.

mod call;
mod class;
pub mod gdc;
mod guard;
mod names;
mod statement;
mod states;
mod value;

use crate::ast::{Id, StatementKind, Value, ValueKind};
use crate::check::Checked;
use crate::check::notes::{Notes, Use};
use crate::check::world::{Language, World};
use crate::types::{ClassId, Type};
use crate::walk::{self, Part};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

const RUNTIME: &str = include_str!("../../runtime/ember.gd");
const RUNTIME_PATH: &str = "res://.godot/ember/runtime.gd";

/// One line of the code being made. `text` can hold more lines, for a small function in the middle of a value.
#[derive(Clone, Debug)]
struct Line {
    number: u32,
    indent: usize,
    text: String,
}

/// A value as code.
#[derive(Clone, Debug)]
struct Code {
    text: String,
    /// It gives the same thing when it's read again a moment later: a number, or a variable that nothing else changes.
    is_stable: bool,
}

/// How to get out of the function being made.
#[derive(Clone, Default, PartialEq)]
enum Leave {
    #[default]
    Nothing,
    /// Gives a value of this type
    Value(Type),
    /// The body of an `every`: gives true to stop it
    Every,
}

/// What a `break` stands in, from the outside in.
#[derive(Clone, PartialEq)]
enum Around {
    Loop,
    /// A `switch` made as a loop that runs once. The name of the variable that says `continue` was meant.
    Switch(String),
    Every,
}

/// Facts about the whole project that decide what each class gets.
struct Plan {
    /// Classes and interfaces that somebody looks for with `find`.
    found: HashSet<ClassId>,
    /// Classes that need a clock of their own or have one from a parent.
    clocks: HashSet<ClassId>,
    /// Fields used as the limit of another one: class and name.
    limits: HashSet<(ClassId, String)>,
}

struct Maker<'c, 'p> {
    world: &'c World<'p>,
    notes: &'c Notes,
    plan: &'c Plan,
    file: usize,
    class: ClassId,
    state: Option<String>,
    for_export: bool,
    out: Vec<Line>,
    indent: usize,
    line: u32,
    /// Whether what is made now is no code of the user's, so stepping passes over it.
    is_quiet: bool,
    /// Numbers for the names of things in between.
    count: u32,
    leave: Leave,
    around: Vec<Around>,
    /// Inside a function of a state that waits: the state may be left meanwhile.
    watches_state: bool,
    /// Inside a small function, `after` or `every`.
    is_later: bool,
    /// Inside a static function.
    is_static: bool,
    /// `set health` or `get health` while making that code, or else empty.
    function: String,
    /// Values worked out before, for the rest of a `a?.b.c`.
    known: HashMap<Id, Code>,
    /// In an exported game: objects that were just checked.
    safe: HashSet<String>,
    /// The little classes that hold shared variables, by the type in them.
    boxes: BTreeMap<String, String>,
    /// Scripts without a name of their own, and the constants for them.
    files: BTreeMap<String, String>,
    /// Local variables with `stays`: their limits as code.
    limits: HashMap<Id, (String, String)>,
}

/// The compiled script of one file, as text. For tests, and for looking at what the compiler does.
pub fn text(checked: &Checked, file: usize, for_export: bool) -> String {
    let plan = plan(checked);
    file_text(checked, &plan, file, for_export)
}

/// The same without the marks that only `gdc.rs` understands.
pub fn readable(text: &str) -> String {
    let lines = text.lines().map(|line| {
        let mut parts = line.split(gdc::LINE);
        let (tabs, number, code) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let number: u32 = number.parse().unwrap_or(0);
        let mark = if number & gdc::QUIET != 0 { '.' } else { ' ' };
        format!("{:>4}{mark} {tabs}{}\n", number & !gdc::QUIET, code.replace(gdc::NAME, ""))
    });
    lines.collect()
}

fn file_text(checked: &Checked, plan: &Plan, file: usize, for_export: bool) -> String {
    let mut maker = Maker::new(checked, plan, file, for_export);
    maker.file();
    render(&maker.out)
}

/// One value of a class as the debugger can work it out. `None` when it takes more than one step.
pub fn value(checked: &Checked, file: usize, class: ClassId, state: Option<&str>, value: &Value) -> Option<String> {
    // Godot works out sums and calls while a game is paused, and knows no `if`, `is` or small functions there.
    let mut is_simple = true;
    walk::value(value, &mut |part| {
        let Part::Value(v) = part else { return false };
        is_simple &= !matches!(
            v.kind,
            ValueKind::Choice { .. } | ValueKind::Fallback { .. } | ValueKind::Is { .. } | ValueKind::As { .. } | ValueKind::Lambda { .. }
        );
        is_simple
    });
    if !is_simple {
        return None;
    }
    let plan = plan(checked);
    let mut maker = Maker::new(checked, &plan, file, false);
    (maker.class, maker.state) = (class, state.map(str::to_string));
    let (code, before) = maker.apart(|m| m.value(value));
    (before.is_empty() && !code.text.contains(gdc::LINE) && !code.text.contains("__Ember")).then(|| code.text.replace(gdc::NAME, ""))
}

fn render(lines: &[Line]) -> String {
    let mut out = String::new();
    for line in lines {
        let tabs = "\t".repeat(line.indent);
        let text = line.text.replace('\n', &format!("\n{tabs}"));
        out.push_str(&format!("{tabs}{0}{1}{0}{text}\n", gdc::LINE, line.number));
    }
    out
}

/// Compiles every script into the game's `.godot/ember` folder. The project must be free of errors.
///
/// A game or an editor can be running meanwhile, so a file that stays the same isn't touched, and none is ever gone or half
/// written. Gives the scripts that Forge must read again.
pub fn build(checked: &Checked, folder: &Path) -> Result<Vec<String>, String> {
    let out = folder.join(".godot/ember");
    // Forge reads the first one, an exported game the second.
    write(&out.join("runtime.gd"), RUNTIME.as_bytes())?;
    write(&out.join("runtime.gdc"), &gdc::compile(&numbered(RUNTIME)))?;
    let plan = plan(checked);
    // All of it before the first is written: a fault in here then leaves the last build whole.
    let mut made = Vec::new();
    for (file, source) in checked.world.project.sources.iter().enumerate() {
        let short = source.path.trim_start_matches("res://");
        for (part, for_export) in [("play", false), ("export", true)] {
            let code = file_text(checked, &plan, file, for_export);
            made.push((out.join(part).join(format!("{short}.gdc")), gdc::compile(&code), &source.path, for_export));
        }
    }
    // First, since `player.ember` and `Player.ember` are the same file on Windows.
    let paths: HashSet<&Path> = made.iter().map(|(path, ..)| path.as_path()).collect();
    for part in ["play", "export"] {
        clear(&out.join(part), &paths)?;
    }
    let mut changed = Vec::new();
    for (path, bytes, script, for_export) in &made {
        if write(path, bytes)? && !for_export {
            changed.push((*script).clone());
        }
    }
    write(&folder.join(".godot/global_script_class_cache.cfg"), class_list(checked).as_bytes())?;
    Ok(changed)
}

/// Whether the file is another one now.
fn write(path: &Path, bytes: &[u8]) -> Result<bool, String> {
    if std::fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(false);
    }
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    let made = path.parent().map_or(Ok(()), std::fs::create_dir_all);
    let written = made.and_then(|()| std::fs::write(&new, bytes)).and_then(|()| std::fs::rename(&new, path));
    written.map(|()| true).map_err(|e| format!("can't write {}: {e}", path.display()))
}

/// Removes what was made of scripts that were deleted or renamed since.
fn clear(folder: &Path, made: &HashSet<&Path>) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Ok(()) };
    for entry in entries.flatten() {
        let path = entry.path();
        // Not `path.is_dir()`: that follows a link, and out of the game's folder.
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            clear(&path, made)?;
            // Fails when something is left in it.
            _ = std::fs::remove_dir(&path);
        } else if !made.contains(path.as_path()) {
            // Windows removes a link to a folder only as a folder.
            let gone = std::fs::remove_file(&path).or_else(|e| std::fs::remove_dir(&path).map_err(|_| e));
            gone.map_err(|e| format!("can't clear {}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// The runtime, with a mark for each of its own lines.
fn numbered(code: &str) -> String {
    let lines = code.lines().enumerate().map(|(i, line)| {
        let depth = line.len() - line.trim_start_matches('\t').len();
        format!("{}{1}{2}{1}{3}\n", &line[..depth], gdc::LINE, i + 1, &line[depth..])
    });
    lines.collect()
}

/// The list of class names Godot reads when a game starts.
fn class_list(checked: &Checked) -> String {
    let world = &checked.world;
    let mut rows = Vec::new();
    for (id, class) in world.scripts() {
        let is_main = class.small.is_none() && class.outer.is_none() && !class.path.is_empty();
        let is_named = class.language != Language::Ember || (names::has_global_name(world, id) && !class.is_interface);
        let known = world.class_named(&class.name, class.file) == Some(id);
        if !is_main || !is_named || !known {
            continue;
        }
        let base = world.parent(id).map_or("RefCounted", |p| world.class_name(p));
        let language = if class.language == Language::CSharp { "C#" } else { "GDScript" };
        let tags = world.written(id).map(|w| &w.tags[..]).unwrap_or_default();
        let is_tool = tags.iter().any(|t| t.name.text == "Tool");
        let icon = tags.iter().find(|t| t.name.text == "Icon").and_then(|t| t.arguments.first());
        let icon = match icon.map(|a| &a.value.kind) {
            Some(ValueKind::Text(path)) => path.as_str(),
            _ => "",
        };
        rows.push(format!(
            "{{\"base\": &\"{base}\", \"class\": &\"{}\", \"icon\": \"{icon}\", \"is_abstract\": {}, \"is_tool\": {is_tool}, \"language\": &\"{language}\", \"path\": \"{}\"}}",
            class.name, class.is_abstract, class.path
        ));
    }
    format!("list=[{}]\n", rows.join(", "))
}

fn plan(checked: &Checked) -> Plan {
    let world = &checked.world;
    let mut plan = Plan { found: HashSet::new(), clocks: HashSet::new(), limits: HashSet::new() };
    for (file, source) in world.project.sources.iter().enumerate() {
        let notes = &checked.notes[file];
        let classes = world.scripts().filter(|(_, c)| c.file == file);
        for (id, _) in classes {
            let Some(written) = world.written(id) else { continue };
            let mut needs_clock = false;
            walk::class(written, &mut |part| {
                match part {
                    Part::Statement(s) => {
                        needs_clock |= matches!(
                            s.kind,
                            StatementKind::After { .. }
                                | StatementKind::Every { .. }
                                | StatementKind::Tween(_)
                                | StatementKind::Cooldown { .. }
                        );
                    }
                    Part::Value(v) => {
                        needs_clock |= matches!(v.kind, ValueKind::AwaitTween(_));
                        needs_clock |= matches!(&v.kind, ValueKind::Await(t) if notes.ty(t.id).is_number());
                        if let ValueKind::Call { function, arguments } = &v.kind
                            && let (Some(Use::Special("find" | "find_all")), Some(first)) =
                                (notes.uses.get(&function.id), arguments.first())
                            && let Type::Name(ty) = notes.ty(first.value.id)
                        {
                            plan.found.extend(ty.class());
                        }
                    }
                }
                true
            });
            if needs_clock || world.script(id).is_some_and(|c| !c.states.is_empty()) {
                plan.clocks.insert(id);
            }
            for member in &written.members {
                // Those in a state look at their limits themselves.
                let crate::ast::MemberKind::Field(crate::ast::Field { stays: Some(stays), .. }) = &member.kind else { continue };
                for limit in [&stays.low, &stays.high] {
                    walk::value(limit, &mut |part| {
                        if let Part::Value(v) = part
                            && let Some(Use::Member { member, state: None }) = notes.uses.get(&v.id)
                            && let (Some(owner), crate::check::world::MemberKind::Field(_)) = (member.owner, &member.kind)
                        {
                            plan.limits.insert((owner, member.name.clone()));
                        }
                        true
                    });
                }
            }
        }
        debug_assert!(source.path.ends_with(".ember"));
    }
    plan
}

impl<'c, 'p> Maker<'c, 'p> {
    fn new(checked: &'c Checked<'p>, plan: &'c Plan, file: usize, for_export: bool) -> Self {
        Maker {
            world: &checked.world,
            notes: &checked.notes[file],
            plan,
            file,
            class: ClassId(0),
            state: None,
            for_export,
            out: Vec::new(),
            indent: 0,
            line: 1,
            is_quiet: true,
            count: 0,
            leave: Leave::Nothing,
            around: Vec::new(),
            watches_state: false,
            is_later: false,
            is_static: false,
            function: String::new(),
            known: HashMap::new(),
            safe: HashSet::new(),
            boxes: BTreeMap::new(),
            files: BTreeMap::new(),
            limits: HashMap::new(),
        }
    }

    fn push(&mut self, text: impl Into<String>) {
        self.out.push(Line { number: self.number(), indent: self.indent, text: text.into() });
    }

    /// The line that is made now, as the debugger is told about it.
    fn number(&self) -> u32 {
        if self.is_quiet { self.line | gdc::QUIET } else { self.line }
    }

    /// What comes now is made of this part of the user's code.
    fn at(&mut self, span: crate::source::Span) {
        self.is_quiet = false;
        self.line = self.world.project.sources[self.file].lines.line(span.start);
    }

    /// What comes now only belongs to this part of the user's code: it is no step of its own.
    fn quietly_at(&mut self, span: crate::source::Span) {
        self.at(span);
        self.is_quiet = true;
    }

    fn quietly(&mut self, make: impl FnOnce(&mut Self)) {
        let before = std::mem::replace(&mut self.is_quiet, true);
        make(self);
        self.is_quiet = before;
    }

    /// The lines made since then are no steps. What is in a small function on them still can be.
    fn quiet_since(&mut self, start: usize) {
        self.out[start..].iter_mut().for_each(|line| line.number |= gdc::QUIET);
    }

    fn name(&mut self, start: &str) -> String {
        self.count += 1;
        format!("__{start}{}", self.count)
    }

    /// Runs `make` one level deeper.
    fn deeper<T>(&mut self, make: impl FnOnce(&mut Self) -> T) -> T {
        self.indent += 1;
        // What is checked in a branch isn't checked after it.
        let safe = self.safe.clone();
        let result = make(self);
        self.safe = safe.intersection(&self.safe).cloned().collect();
        self.indent -= 1;
        result
    }

    /// Runs `make` and keeps its lines apart.
    fn apart<T>(&mut self, make: impl FnOnce(&mut Self) -> T) -> (T, Vec<Line>) {
        let before = std::mem::take(&mut self.out);
        let result = make(self);
        (result, std::mem::replace(&mut self.out, before))
    }

    /// A body: it can't be empty in GDScript.
    fn body_lines(&mut self, make: impl FnOnce(&mut Self)) {
        let start = self.out.len();
        self.deeper(make);
        if self.out.len() == start {
            self.deeper(|m| m.quietly(|m| m.push("pass")));
        }
    }

    fn ty(&self, id: Id) -> &Type {
        self.notes.ty(id)
    }
}
