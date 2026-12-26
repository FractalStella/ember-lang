//! Finds mistakes: knows the type of every value and checks the whole project at once.

mod call;
mod class;
pub mod fit;
pub mod flow;
pub mod linq;
mod member;
pub mod notes;
mod operator;
mod scene;
mod statement;
mod value;
pub mod waits;
pub mod world;

use crate::ast::Id;
use crate::godot::Godot;
use crate::project::Project;
use crate::source::{Level, Problem, Span};
use crate::types::{ClassId, Type};
use flow::Flow;
use notes::Notes;
pub use statement::TRANSITIONS;
use std::collections::{HashMap, HashSet};
use world::{Place, World};

/// The problems of each `.ember` file, in the order of `Project::sources`.
#[derive(Default)]
pub struct Problems {
    pub files: Vec<Vec<Problem>>,
}

impl Problems {
    pub fn add(&mut self, file: usize, problem: Problem) {
        if let Some(list) = self.files.get_mut(file).filter(|list| !list.contains(&problem)) {
            list.push(problem);
        }
    }

    pub fn has_errors(&self) -> bool {
        self.files.iter().flatten().any(|p| p.is_error())
    }
}

pub struct Checked<'p> {
    pub world: World<'p>,
    /// One for each file.
    pub notes: Vec<Notes>,
    pub problems: Problems,
}

pub fn check<'p>(project: &'p Project, godot: &'p Godot) -> Checked<'p> {
    let mut problems = Problems { files: project.sources.iter().map(|s| s.parsed.problems.clone()).collect() };
    let world = World::new(project, godot, &mut problems);
    let notes = project.sources.iter().map(|s| Notes::new(s.parsed.file.ids)).collect();
    let mut checker = Checker {
        world: &world,
        problems,
        notes,
        file: 0,
        class: None,
        state: None,
        function: Function::default(),
        scopes: Vec::new(),
        flow: Flow::default(),
        used: HashSet::new(),
        filled: HashSet::new(),
        checks: Vec::new(),
        goes: HashSet::new(),
        is_statement: None,
        awaited: None,
        inside_int: false,
        called: None,
        asked: None,
        changing_defaults: HashSet::new(),
        skipped_defaults: Vec::new(),
        loaded_scenes: Vec::new(),
    };
    for file in 0..project.sources.len() {
        checker.check_file(file);
    }
    checker.check_the_checks();
    checker.check_unused();
    checker.check_scenes();
    checker.check_skipped_defaults();
    let (mut problems, notes) = (checker.problems, checker.notes);
    for (source, list) in project.sources.iter().zip(&mut problems.files) {
        list.retain(|p| !is_silenced(source, p, project));
        keep_causes(source, list);
        for problem in list.iter_mut() {
            if let Level::Warning(name) = problem.level
                && project.settings.warnings.get(name).is_some_and(|w| w == "error")
            {
                problem.level = Level::Error;
            }
        }
        list.sort_by_key(|p| p.span.start);
    }
    Checked { world, notes, problems }
}

/// A line that can't be read gives one problem. The others only follow from it: the reader is lost, and the checks see half
/// a line.
fn keep_causes(source: &crate::project::Source, list: &mut Vec<Problem>) {
    let line = |p: &Problem| source.lines.line(p.span.start);
    let mut causes = std::collections::HashMap::new();
    for problem in &source.parsed.problems {
        causes.entry(line(problem)).or_insert(problem);
    }
    let causes: std::collections::HashMap<_, Problem> = causes
        .into_iter()
        .map(|(at, first)| {
            // A missing sign is often only where the reader noticed; a wrong word before it says more.
            let before = list.iter().filter(|p| p.is_error() && line(p) == at && p.span.start < first.span.start);
            let cause = before.min_by_key(|p| p.span.start).filter(|_| first.message.ends_with(crate::parser::MISSING));
            (at, cause.unwrap_or(first).clone())
        })
        .collect();
    list.retain(|p| causes.get(&line(p)).is_none_or(|cause| cause == p));
}

/// `// ignore: name` on the same line, or `off` in the project's settings.
fn is_silenced(source: &crate::project::Source, problem: &Problem, project: &Project) -> bool {
    let Level::Warning(name) = problem.level else { return false };
    let line = source.lines.line(problem.span.start);
    let ignored = source.parsed.comments.iter().filter(|c| source.lines.line(c.span.start) == line);
    let ignored = ignored.filter_map(|c| c.text.trim_start_matches('/').trim().strip_prefix("ignore:"));
    ignored.flat_map(|names| names.split(',')).any(|n| n.trim() == name) || project.settings.warnings.get(name).is_some_and(|w| w == "off")
}

/// A class, and its function that gives a default value.
type MadeDefault = (ClassId, std::sync::Arc<str>);

/// What `break` and `continue` would leave.
#[derive(Clone, Copy, PartialEq)]
enum Around {
    Loop,
    Switch,
    Every,
}

/// What a kind of function can't do.
#[derive(Clone, Copy, Default, PartialEq)]
enum Limit {
    #[default]
    None,
    /// `exit()`
    Exit,
    Getter,
    Setter,
    Constructor,
    Linq,
    /// The value of a field
    Field,
}

/// The function being checked.
#[derive(Default)]
struct Function {
    name: String,
    /// `None` for `void`.
    gives: Option<Type>,
    /// A small function without a written type: what its `return`s gave so far.
    found: Option<Vec<Type>>,
    is_static: bool,
    /// Runs every frame
    is_every_frame: bool,
    /// A parent class or an interface asks for these parameters, needed here or not.
    parameters_are_given: bool,
    limit: Limit,
    /// How many small functions and delayed lines are around this code.
    depth: usize,
    around: Vec<Around>,
    /// What is known at each `break` out of the innermost loops.
    breaks: Vec<Vec<Flow>>,
    /// Everything the whole function gives a new value.
    changed: HashSet<String>,
}

struct Variable {
    id: Id,
    ty: Type,
    span: Span,
    depth: usize,
    is_const: bool,
    is_used: bool,
    is_captured: bool,
    is_changed: bool,
    /// Loop variables, parameters...: no warning when nobody uses them.
    may_be_unused: bool,
    /// The numbers it stays between, when they are known.
    limits: Option<(f64, f64)>,
}

struct Checker<'w, 'p> {
    world: &'w World<'p>,
    problems: Problems,
    notes: Vec<Notes>,
    file: usize,
    class: Option<ClassId>,
    state: Option<String>,
    function: Function,
    scopes: Vec<HashMap<String, Variable>>,
    flow: Flow,
    /// Members that somebody uses.
    used: HashSet<(ClassId, String)>,
    /// `late` fields that somebody fills.
    filled: HashSet<(ClassId, String)>,
    /// Every `check`, with its file: looked at once all files are done.
    checks: Vec<(usize, crate::ast::Value)>,
    /// Classes with a `go` in them.
    goes: HashSet<ClassId>,
    /// The value that is a whole statement, so nobody looks at what it gives.
    is_statement: Option<Id>,
    /// The call that an `await` waits for.
    awaited: Option<Id>,
    /// Default values that depend on the object, by the name of the function that gives them.
    changing_defaults: HashSet<MadeDefault>,
    /// Those that a call leaves out, while giving a later one: with the name of the parameter.
    skipped_defaults: Vec<(usize, Span, String, MadeDefault)>,
    /// The function of the call that is being looked at.
    called: Option<Id>,
    /// The value before a `?.`
    asked: Option<Id>,
    /// Directly inside `int(...)`: losing the half is on purpose.
    inside_int: bool,
    /// Each `load("res://....tscn")`: the scene, and the file and place of the code.
    loaded_scenes: Vec<(String, usize, Span)>,
}

impl<'w, 'p> Checker<'w, 'p> {
    fn error(&mut self, span: Span, message: impl Into<String>) {
        // One error per place, as when reading: the first is the cause.
        let known = self.problems.files.get(self.file).is_some_and(|list| list.iter().any(|p| p.is_error() && p.span == span));
        if !known {
            self.problems.add(self.file, Problem::error(span, message));
        }
    }

    fn warn(&mut self, span: Span, name: &'static str, message: impl Into<String>) {
        self.problems.add(self.file, Problem::warning(span, name, message));
    }

    fn note(&mut self) -> &mut Notes {
        &mut self.notes[self.file]
    }

    fn place(&self) -> Place {
        Place { file: self.file, class: self.class }
    }

    fn text(&self, span: Span) -> &'p str {
        span.text(&self.world.project.sources[self.file].text)
    }

    fn resolve(&mut self, ty: &crate::ast::TypeRef) -> Type {
        let found = self.world.resolve(ty, self.place(), &mut self.problems);
        self.check_visible(&found, ty.span);
        found
    }

    fn godot(&self, name: &str) -> Type {
        self.world.godot_class(name).map_or(Type::Unknown, Type::Class)
    }

    /// Whether the class being checked is a node, which game words need.
    fn is_node(&self) -> bool {
        self.class.is_some_and(|c| self.world.is_godot_kind(c, "Node"))
    }

    fn need_node(&mut self, span: Span, word: &str) {
        if !self.is_node() {
            self.error(span, format!("{word} needs a class that is a node"));
        }
    }

    // Variables

    fn declare(&mut self, name: &crate::ast::Name, id: Id, ty: Type) {
        if name.text.is_empty() {
            return;
        }
        if name.text != "_" {
            if self.scopes.iter().any(|s| s.contains_key(&name.text)) {
                self.error(name.span, format!("{} already exists here", name.text));
            } else if self.function.limit != Limit::Constructor && !self.function.is_static && self.is_field(&name.text) {
                self.warn(name.span, "same_name", format!("{} hides the field with the same name", name.text));
            }
        }
        // `_` is for what nobody needs: there can be more of them, and none can be read.
        let known = if name.text == "_" { format!("__unused_{id}") } else { name.text.clone() };
        self.note().locals.insert(id, notes::Local { name: known.clone(), ty: ty.clone(), is_shared: false });
        let variable = Variable {
            id,
            ty,
            span: name.span,
            depth: self.function.depth,
            is_const: false,
            is_used: false,
            is_captured: false,
            is_changed: false,
            may_be_unused: known.starts_with('_'),
            limits: None,
        };
        self.scopes.last_mut().expect("a function has a scope").insert(known, variable);
    }

    fn is_field(&self, name: &str) -> bool {
        let member = self.class.and_then(|c| self.world.member(c, name));
        // Godot has thousands of properties: hiding `name` or `position` is normal in a small function.
        member.is_some_and(|m| matches!(&m.kind, world::MemberKind::Field(f) if !f.is_godot))
    }

    fn variable(&mut self, name: &str) -> Option<&mut Variable> {
        self.scopes.iter_mut().rev().find_map(|s| s.get_mut(name))
    }

    fn in_scope<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        self.scopes.push(HashMap::new());
        let result = run(self);
        let scope = self.scopes.pop().expect("pushed above");
        let mut unused: Vec<(Span, String)> = Vec::new();
        for (name, variable) in scope {
            if variable.is_captured
                && variable.is_changed
                && let Some(local) = self.note().locals.get_mut(&variable.id)
            {
                local.is_shared = true;
            }
            if !variable.is_used && !variable.may_be_unused {
                unused.push((variable.span, name));
            }
        }
        unused.sort_by_key(|u| u.0.start);
        for (span, name) in unused {
            self.warn(span, "unused", format!("nobody uses {name}"));
        }
        result
    }

    /// Checks code that runs at another time: a small function or a delayed line.
    fn later<T>(&mut self, run: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.flow.clone();
        // What was checked still holds for variables that never change, but any field can be different by then.
        let locals: HashSet<String> = self
            .scopes
            .iter()
            .flat_map(|s| s.values())
            .filter(|v| !self.function.changed.contains(self.text(v.span)))
            .map(|v| v.id.to_string())
            .collect();
        self.flow.facts.retain(|path, _| locals.contains(path.as_str()));
        self.flow.destroyed.clear();
        self.flow.ended = false;
        self.function.depth += 1;
        let around = std::mem::take(&mut self.function.around);
        let breaks = std::mem::take(&mut self.function.breaks);
        let result = run(self);
        self.function.around = around;
        self.function.breaks = breaks;
        self.function.depth -= 1;
        self.flow = before;
        result
    }
}
