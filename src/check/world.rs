//! Every class, enum and autoload of the project together with Godot's, and what is in them.

use super::Problems;
use crate::ast::{self, Access, MemberKind as Written, Small};
use crate::godot::{self, Godot, Parameter};
use crate::project::gdscript::{self, Script};
use crate::project::{Project, Source};
use crate::source::{Problem, Span};
use crate::types::{ClassId, EnumId, Type};
use std::collections::HashMap;
use std::rc::Rc;

/// The classes Ember's own runtime offers, like the answer of `cast_ray`.
const RUNTIME: &str = include_str!("../../runtime/ember.gd");
const RUNTIME_CLASSES: [&str; 2] = ["RayHit2D", "RayHit3D"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Ember,
    GDScript,
    CSharp,
    /// Part of Ember's runtime
    Runtime,
}

pub struct Class {
    pub name: String,
    /// The script it is in.
    pub path: String,
    pub language: Language,
    /// For Ember: which file, and which of its small classes. `None` is the main one.
    pub file: usize,
    pub small: Option<usize>,
    /// For a class inside a GDScript class.
    pub outer: Option<ClassId>,
    pub is_interface: bool,
    pub is_abstract: bool,
    pub is_private: bool,
    pub parent: Option<ClassId>,
    pub interfaces: Vec<ClassId>,
    pub members: HashMap<String, Member>,
    pub states: Vec<State>,
    /// `None` when it has no constructor of its own.
    pub constructor: Option<Rc<[Parameter]>>,
}

pub struct State {
    pub name: String,
    pub is_override: bool,
    pub members: HashMap<String, Member>,
}

pub struct Enum {
    pub name: String,
    pub owner: Option<ClassId>,
    /// The file of an enum outside any class.
    pub path: String,
    pub values: Vec<String>,
    pub is_flags: bool,
    /// Godot's own mix with whole numbers.
    pub is_godot: bool,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    /// The class that has it. `None` for what is global.
    pub owner: Option<ClassId>,
    pub kind: MemberKind,
    pub access: Access,
    pub is_static: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum MemberKind {
    Field(Field),
    Function(Rc<Function>),
    Signal(Rc<[Parameter]>),
    Constant(Type),
    Enum(EnumId),
}

#[derive(Clone, Debug)]
pub struct Field {
    pub ty: Type,
    pub is_readonly: bool,
    pub is_late: bool,
    pub is_export: bool,
    /// Has a `set` block
    pub has_setter: bool,
    pub is_godot: bool,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub parameters: Rc<[Parameter]>,
    /// `Void` when it gives nothing.
    pub gives: Type,
    /// It has an `await` in it.
    pub waits: bool,
    pub is_abstract: bool,
    pub is_open: bool,
    /// It promises not to change anything.
    pub is_const: bool,
    /// The name Godot calls it by, like `_process`.
    pub callback: Option<String>,
    /// Only states have it, not the class itself.
    pub only_in_states: bool,
}

impl Function {
    pub fn empty() -> Function {
        Function {
            parameters: Rc::new([]),
            gives: Type::Void,
            waits: false,
            is_abstract: false,
            is_open: false,
            is_const: false,
            callback: None,
            only_in_states: false,
        }
    }
}

pub struct World<'p> {
    pub project: &'p Project,
    pub godot: &'p Godot,
    /// Their ids follow on Godot's.
    classes: Vec<Class>,
    enums: Vec<Enum>,
    /// Classes known by name everywhere.
    names: HashMap<String, ClassId>,
    /// Enums that belong to no class.
    pub enum_names: HashMap<String, EnumId>,
    /// `private class`: only for its own file.
    private: HashMap<(usize, String), ClassId>,
    /// The type of the object each autoload is.
    pub autoloads: HashMap<String, Type>,
    /// The main class of each script.
    pub by_path: HashMap<String, ClassId>,
}

/// Where a name is used: decides which names can be seen.
#[derive(Clone, Copy)]
pub struct Place {
    pub file: usize,
    pub class: Option<ClassId>,
}

impl<'p> World<'p> {
    pub fn new(project: &'p Project, godot: &'p Godot, problems: &mut Problems) -> World<'p> {
        let mut world = World {
            project,
            godot,
            classes: Vec::new(),
            enums: Vec::new(),
            names: HashMap::new(),
            enum_names: HashMap::new(),
            private: HashMap::new(),
            autoloads: HashMap::new(),
            by_path: HashMap::new(),
        };
        for e in &godot.enums {
            let owner = godot.class_ids.get(e.owner).copied();
            let values = e.values.iter().map(|v| v.0.to_string()).collect();
            world.enums.push(Enum { name: e.name.into(), owner, path: String::new(), values, is_flags: e.is_flags, is_godot: true });
        }
        let runtime = gdscript::read(RUNTIME);
        for script in runtime.classes.iter().filter(|c| c.name.as_deref().is_some_and(|n| RUNTIME_CLASSES.contains(&n))) {
            world.add_script("", script, Language::Runtime, None);
        }
        for (path, script) in &project.scripts {
            world.add_script(path, script, if script.is_csharp { Language::CSharp } else { Language::GDScript }, None);
        }
        for (file, source) in project.sources.iter().enumerate() {
            world.add_source(file, source, problems);
        }
        world.link(problems);
        world.fill(problems);
        world.add_autoloads();
        world
    }

    fn first_id(&self) -> u32 {
        self.godot.classes.len() as u32
    }

    fn next_id(&self) -> ClassId {
        ClassId(self.first_id() + self.classes.len() as u32)
    }

    /// `None` for Godot's own classes.
    pub fn script(&self, id: ClassId) -> Option<&Class> {
        self.classes.get(id.0.checked_sub(self.first_id())? as usize)
    }

    fn script_mut(&mut self, id: ClassId) -> &mut Class {
        let index = (id.0 - self.first_id()) as usize;
        &mut self.classes[index]
    }

    pub fn scripts(&self) -> impl Iterator<Item = (ClassId, &Class)> {
        self.classes.iter().enumerate().map(|(i, c)| (ClassId(self.first_id() + i as u32), c))
    }

    pub fn enumeration(&self, id: EnumId) -> &Enum {
        &self.enums[id.0 as usize]
    }

    pub fn class_name(&self, id: ClassId) -> &str {
        self.script(id).map_or_else(|| self.godot.class(id).name, |c| &c.name)
    }

    /// The class as written, for Ember's own.
    pub fn written(&self, id: ClassId) -> Option<&'p ast::Class> {
        let class = self.script(id).filter(|c| c.language == Language::Ember)?;
        let file = &self.project.sources[class.file].parsed.file;
        match class.small {
            None => file.main.as_ref(),
            Some(i) => match &file.small[i] {
                Small::Class(class) => Some(class),
                Small::Enum(_) => None,
            },
        }
    }

    /// The members a class writes itself, or those of one of its states.
    pub fn written_members(&self, id: ClassId, state: Option<&str>) -> Vec<&'p ast::Member> {
        let Some(written) = self.written(id) else { return Vec::new() };
        let Some(state) = state else { return written.members.iter().collect() };
        let states = written.members.iter().filter_map(|m| match &m.kind {
            Written::State(s) if s.name.text == state => Some(&s.members),
            _ => None,
        });
        states.flatten().collect()
    }

    fn add_name(&mut self, name: &str, id: ClassId, problem: Option<(usize, Span, &mut Problems)>) {
        if name.is_empty() {
            return;
        }
        let taken =
            self.names.get(name).map(|old| self.script(*old).map_or_else(String::new, |c| c.path.trim_start_matches("res://").to_string()));
        let taken = taken.or_else(|| self.godot.class_ids.contains_key(name).then(String::new));
        let Some(place) = taken else {
            self.names.insert(name.to_string(), id);
            return;
        };
        if let Some((file, span, problems)) = problem {
            let place = if place.is_empty() { "in Godot".to_string() } else { format!("in {place}") };
            problems.add(file, Problem::error(span, format!("{name} already exists {place}")));
        }
    }

    fn add_script(&mut self, path: &str, script: &Script, language: Language, outer: Option<ClassId>) {
        let id = self.next_id();
        let name = script.name.clone().unwrap_or_else(|| path.rsplit('/').next().unwrap_or("").to_string());
        self.classes.push(Class {
            name: name.clone(),
            path: path.to_string(),
            language,
            file: usize::MAX,
            small: None,
            outer,
            is_interface: false,
            is_abstract: script.is_abstract,
            is_private: false,
            parent: None,
            interfaces: Vec::new(),
            members: HashMap::new(),
            states: Vec::new(),
            constructor: None,
        });
        if outer.is_none() {
            if script.name.is_some() {
                self.add_name(&name, id, None);
            }
            if !path.is_empty() {
                self.by_path.insert(path.to_string(), id);
            }
        }
        for class in &script.classes {
            self.add_script(path, class, language, Some(id));
        }
    }

    fn add_source(&mut self, file: usize, source: &Source, problems: &mut Problems) {
        let tree = &source.parsed.file;
        let small = tree.small.iter().enumerate().filter_map(|(i, s)| match s {
            Small::Class(class) => Some((Some(i), class)),
            Small::Enum(_) => None,
        });
        for (small, class) in tree.main.iter().map(|c| (None, c)).chain(small) {
            let id = self.next_id();
            self.classes.push(Class {
                name: class.name.text.clone(),
                path: source.path.clone(),
                language: Language::Ember,
                file,
                small,
                outer: None,
                is_interface: class.is_interface,
                is_abstract: class.is_abstract,
                is_private: class.is_private,
                parent: None,
                interfaces: Vec::new(),
                members: HashMap::new(),
                states: Vec::new(),
                constructor: None,
            });
            if class.is_private {
                self.private.insert((file, class.name.text.clone()), id);
            } else {
                self.add_name(&class.name.text, id, Some((file, class.name.span, problems)));
            }
            if small.is_none() {
                self.by_path.insert(source.path.clone(), id);
            }
        }
        for small in &tree.small {
            if let Small::Enum(e) = small {
                let id = self.add_enum(e, None, &source.path);
                if self.enum_names.insert(e.name.text.clone(), id).is_some() {
                    problems.add(file, Problem::error(e.name.span, format!("{} already exists", e.name.text)));
                }
            }
        }
    }

    fn add_enum(&mut self, e: &ast::Enum, owner: Option<ClassId>, path: &str) -> EnumId {
        let values = e.values.iter().map(|(n, _)| n.text.clone()).collect();
        self.enums.push(Enum { name: e.name.text.clone(), owner, path: path.to_string(), values, is_flags: false, is_godot: false });
        EnumId(self.enums.len() as u32 - 1)
    }

    /// Finds what each class is built on.
    fn link(&mut self, problems: &mut Problems) {
        for index in 0..self.classes.len() {
            let id = ClassId(self.first_id() + index as u32);
            let class = &self.classes[index];
            let counted = self.godot.class_ids.get("RefCounted").copied();
            if class.language != Language::Ember {
                let parent = self.script_source(id).and_then(|s| s.parent.clone());
                self.classes[index].parent =
                    parent.and_then(|p| self.find_script_class(&p, id)).filter(|p| !self.is_built_on(*p, id)).or(counted);
                continue;
            }
            let (file, written) = (class.file, self.written(id).expect("an Ember class has its source"));
            let place = Place { file, class: Some(id) };
            let (mut parent, mut interfaces) = (None, Vec::new());
            for base in &written.bases {
                let found = self.resolve(base, place, problems);
                let Type::Class(found) = found else {
                    if !found.is_unknown() {
                        problems.add(file, Problem::error(base.span, format!("a class can't be built on {}", self.a(&found))));
                    }
                    continue;
                };
                let is_interface = self.script(found).is_some_and(|c| c.is_interface);
                if self.is_built_on(found, id) {
                    problems.add(file, Problem::error(base.span, format!("{} can't be built on itself", written.name.text)));
                } else if is_interface {
                    interfaces.push(found);
                } else if written.is_interface {
                    problems.add(file, Problem::error(base.span, "an interface can only be built on interfaces"));
                } else if parent.is_some() {
                    problems.add(file, Problem::error(base.span, "a class can only be built on one other class"));
                } else if self.script(found).is_some_and(|c| c.language == Language::CSharp) {
                    problems.add(file, Problem::error(base.span, "Godot can't build a class on one from C#"));
                } else {
                    parent = Some(found);
                }
            }
            let class = &mut self.classes[index];
            class.parent = parent.or(if class.is_interface { None } else { counted });
            class.interfaces = interfaces;
        }
    }

    /// The GDScript or C# file a class was read from.
    fn script_source(&self, id: ClassId) -> Option<Script> {
        let class = self.script(id)?;
        if class.language == Language::Runtime {
            return gdscript::read(RUNTIME).classes.into_iter().find(|c| c.name.as_ref() == Some(&class.name));
        }
        match class.outer {
            None => self.project.scripts.get(&class.path).cloned(),
            Some(outer) => self.script_source(outer)?.classes.into_iter().find(|c| c.name.as_ref() == Some(&class.name)),
        }
    }

    /// A class by the name GDScript uses for it: its own inner classes first.
    fn find_script_class(&self, name: &str, from: ClassId) -> Option<ClassId> {
        if name.starts_with("res://") {
            return self.by_path.get(name).copied();
        }
        let (first, rest) = name.split_once('.').map_or((name, None), |(a, b)| (a, Some(b)));
        let script = self.script(from)?;
        let inner = |outer: ClassId, name: &str| self.scripts().find(|(_, c)| c.outer == Some(outer) && c.name == name).map(|(id, _)| id);
        let found = inner(from, first)
            .or_else(|| script.outer.and_then(|o| inner(o, first)))
            .or_else(|| self.names.get(first).copied())
            .or_else(|| self.godot.class_ids.get(first).copied())?;
        rest.map_or(Some(found), |rest| inner(found, rest))
    }

    fn fill(&mut self, problems: &mut Problems) {
        for index in 0..self.classes.len() {
            let id = ClassId(self.first_id() + index as u32);
            if self.classes[index].language == Language::Ember {
                // Enums first: fields and functions of any class may use them.
                let written = self.written(id).expect("an Ember class has its source");
                let path = self.classes[index].path.clone();
                for member in &written.members {
                    if let Written::Enum(e) = &member.kind {
                        let kind = MemberKind::Enum(self.add_enum(e, Some(id), &path));
                        self.add_member(id, member, &e.name, kind, problems);
                    }
                }
            } else {
                self.fill_script(id);
            }
        }
        for index in 0..self.classes.len() {
            if self.classes[index].language == Language::Ember {
                self.fill_class(ClassId(self.first_id() + index as u32), problems);
            }
        }
        self.add_state_functions();
    }

    fn fill_script(&mut self, id: ClassId) {
        let Some(script) = self.script_source(id) else { return };
        for member in &script.members {
            if let gdscript::MemberKind::Enum(values) = &member.kind {
                self.enums.push(Enum {
                    name: member.name.clone(),
                    owner: Some(id),
                    path: String::new(),
                    values: values.clone(),
                    is_flags: false,
                    is_godot: true,
                });
                let kind = MemberKind::Enum(EnumId(self.enums.len() as u32 - 1));
                self.script_mut(id).members.insert(member.name.clone(), godot_member(&member.name, Some(id), kind, true));
            }
        }
        for member in &script.members {
            let parameters = |list: &[gdscript::Parameter]| -> Rc<[Parameter]> {
                list.iter()
                    .map(|p| Parameter {
                        name: p.name.as_str().into(),
                        ty: self.script_type(p.ty.as_deref(), id),
                        optional: p.optional,
                        default: None,
                    })
                    .collect()
            };
            let kind = match &member.kind {
                gdscript::MemberKind::Variable(ty) => MemberKind::Field(Field {
                    ty: self.script_type(ty.as_deref(), id),
                    is_readonly: false,
                    is_late: false,
                    is_export: false,
                    has_setter: false,
                    is_godot: false,
                }),
                gdscript::MemberKind::Constant(ty) => MemberKind::Constant(self.script_type(ty.as_deref(), id)),
                gdscript::MemberKind::Signal(list) => MemberKind::Signal(parameters(list)),
                gdscript::MemberKind::Enum(_) => continue,
                gdscript::MemberKind::Function { parameters: list, gives } => MemberKind::Function(Rc::new(Function {
                    parameters: parameters(list),
                    gives: self.script_type(gives.as_deref(), id),
                    waits: false,
                    is_abstract: false,
                    is_open: false,
                    is_const: false,
                    callback: None,
                    only_in_states: false,
                })),
            };
            if let (MemberKind::Function(function), "_init") = (&kind, member.name.as_str()) {
                self.script_mut(id).constructor = Some(function.parameters.clone());
            }
            let is_static = member.is_static || matches!(kind, MemberKind::Constant(_));
            let made = godot_member(&member.name, Some(id), kind, is_static);
            self.script_mut(id).members.insert(member.name.clone(), made);
        }
    }

    /// A type as GDScript writes it. Without one it could be anything.
    fn script_type(&self, text: Option<&str>, id: ClassId) -> Type {
        let Some(text) = text else { return Type::Variant };
        if let Some(item) = text.strip_prefix("Array[") {
            return Type::list(self.script_type(Some(item.trim_end_matches(']')), id));
        }
        if let Some((key, value)) = text.strip_prefix("Dictionary[").and_then(|t| t.trim_end_matches(']').split_once(',')) {
            return Type::dictionary(self.script_type(Some(key.trim()), id), self.script_type(Some(value.trim()), id));
        }
        if let Some(class) = self.find_script_class(text, id) {
            return Type::Class(class);
        }
        let (owner, name) = text.rsplit_once('.').map_or((None, text), |(o, n)| (Some(o), n));
        let mut owner = match owner {
            Some(owner) => self.find_script_class(owner, id),
            None => Some(id),
        };
        while let Some(class) = owner {
            if let Some(Member { kind: MemberKind::Enum(e), .. }) = self.member(class, name) {
                return Type::Enum(e);
            }
            owner = self.script(class).and_then(|c| c.outer);
        }
        self.builtin(text).unwrap_or(Type::Variant)
    }

    /// Godot's values and global enums, by Godot's names.
    fn builtin(&self, name: &str) -> Option<Type> {
        let ty = match name {
            "Array" => Type::list(Type::Variant),
            "Dictionary" => Type::dictionary(Type::Variant, Type::Variant),
            "String" | "string" => Type::Text,
            "int" => Type::Int,
            "float" => Type::Float,
            "bool" => Type::Bool,
            "void" => Type::Void,
            "Variant" => Type::Variant,
            _ => match self.godot.values.get(name) {
                Some(value) => Type::Value(value.name),
                None => match self.godot.globals.get(name) {
                    Some(godot::Member::Enum(id)) => Type::Enum(*id),
                    _ => return None,
                },
            },
        };
        Some(ty)
    }

    fn add_member(&mut self, id: ClassId, written: &ast::Member, name: &ast::Name, kind: MemberKind, problems: &mut Problems) {
        if name.text.is_empty() {
            return;
        }
        let is_static = written.modifiers.is_static || matches!(kind, MemberKind::Constant(_) | MemberKind::Enum(_));
        let member =
            Member { name: name.text.clone(), owner: Some(id), kind, access: written.modifiers.access, is_static, span: name.span };
        let class = self.script_mut(id);
        let file = class.file;
        if class.members.insert(name.text.clone(), member).is_some() {
            problems.add(file, Problem::error(name.span, format!("{} already exists in {}", name.text, self.class_name(id))));
        }
    }

    fn fill_class(&mut self, id: ClassId, problems: &mut Problems) {
        let class = self.script(id).expect("only called for Ember's classes");
        let (file, place) = (class.file, Place { file: class.file, class: Some(id) });
        let written = self.written(id).expect("an Ember class has its source");
        for member in &written.members {
            match &member.kind {
                Written::Constructor { function, .. } => {
                    if function.name.text != written.name.text {
                        let message = format!("{} needs a type before it, like void", function.name.text);
                        problems.add(file, Problem::error(function.name.span, message));
                        continue;
                    }
                    let parameters = self.parameters(&function.parameters, place, problems);
                    if self.script_mut(id).constructor.replace(parameters).is_some() {
                        problems.add(file, Problem::error(function.name.span, "a class has one constructor: use default values"));
                    }
                }
                Written::State(state) => {
                    let mut members = HashMap::new();
                    for inner in &state.members {
                        let Some((name, kind)) = self.member_kind(inner, place, problems) else { continue };
                        let made = Member {
                            name: name.text.clone(),
                            owner: Some(id),
                            kind,
                            access: Access::Private,
                            is_static: false,
                            span: name.span,
                        };
                        if members.insert(name.text.clone(), made).is_some() {
                            problems.add(file, Problem::error(name.span, format!("{} already exists in {}", name.text, state.name.text)));
                        }
                    }
                    let twice = self.script(id).is_some_and(|c| c.states.iter().any(|s| s.name == state.name.text));
                    if twice {
                        problems.add(file, Problem::error(state.name.span, format!("state {} already exists", state.name.text)));
                    }
                    let state = State { name: state.name.text.clone(), is_override: state.is_override, members };
                    self.script_mut(id).states.push(state);
                }
                _ => {
                    if let Some((name, kind)) = self.member_kind(member, place, problems) {
                        self.add_member(id, member, name, kind, problems);
                    }
                }
            }
        }
    }

    fn member_kind<'a>(&self, member: &'a ast::Member, place: Place, problems: &mut Problems) -> Option<(&'a ast::Name, MemberKind)> {
        let m = &member.modifiers;
        Some(match &member.kind {
            Written::Field(field) => {
                let ty = self.resolve(&field.ty, place, problems);
                let kind = if m.is_const {
                    MemberKind::Constant(ty)
                } else {
                    MemberKind::Field(Field {
                        ty,
                        is_readonly: m.is_readonly || (field.get.is_some() && field.set.is_none()),
                        is_late: m.is_late,
                        is_export: member.tags.iter().any(|t| t.name.text == "Export"),
                        has_setter: field.set.is_some(),
                        is_godot: false,
                    })
                };
                (&field.name, kind)
            }
            Written::Signal { name, parameters } => (name, MemberKind::Signal(self.parameters(parameters, place, problems))),
            Written::Function(function) => {
                let gives = function.ty.as_ref().map_or(Type::Void, |t| self.resolve(t, place, problems));
                let parent = place.class.and_then(|c| self.parent_godot_class(c));
                let callback = parent.and_then(|p| self.godot.callback(p, &function.name.text)).map(|(name, _)| name);
                let function_kind = Function {
                    parameters: self.parameters(&function.parameters, place, problems),
                    gives,
                    waits: function.body.as_ref().is_some_and(super::waits::body),
                    is_abstract: function.body.is_none(),
                    is_open: false,
                    is_const: false,
                    callback,
                    only_in_states: false,
                };
                (&function.name, MemberKind::Function(Rc::new(function_kind)))
            }
            _ => return None,
        })
    }

    fn parameters(&self, list: &[ast::Parameter], place: Place, problems: &mut Problems) -> Rc<[Parameter]> {
        let one = |p: &ast::Parameter| Parameter {
            name: p.name.text.as_str().into(),
            ty: self.resolve(&p.ty, place, problems),
            optional: p.default.is_some(),
            default: p.default.as_ref().and_then(plain_text),
        };
        list.iter().map(one).collect()
    }

    /// A function that only states have can still be called on the class.
    fn add_state_functions(&mut self) {
        let mut found = Vec::new();
        for (id, class) in self.scripts() {
            for member in class.states.iter().flat_map(|s| s.members.values()) {
                let MemberKind::Function(function) = &member.kind else { continue };
                let special = function.callback.is_some() || member.name == "enter" || member.name == "exit";
                if !special && self.member(id, &member.name).is_none() {
                    let function = Rc::new(Function { only_in_states: true, ..(**function).clone() });
                    found.push((id, Member { kind: MemberKind::Function(function), access: Access::Public, ..member.clone() }));
                }
            }
        }
        for (id, member) in found {
            self.script_mut(id).members.entry(member.name.clone()).or_insert(member);
        }
    }

    fn add_autoloads(&mut self) {
        for (name, path) in &self.project.settings.autoloads {
            let class = match path.strip_suffix(".tscn") {
                Some(_) => self.scene_class(path),
                None => self.by_path.get(path).copied(),
            };
            self.autoloads.insert(name.clone(), class.map_or(Type::Unknown, Type::Class));
        }
    }

    // What the rest of the compiler asks

    pub fn class_named(&self, name: &str, file: usize) -> Option<ClassId> {
        let private = self.private.get(&(file, name.to_string()));
        private.or_else(|| self.names.get(name)).or_else(|| self.godot.class_ids.get(name)).copied()
    }

    /// Every name a class can be asked for by, for suggestions.
    pub fn class_names(&self) -> impl Iterator<Item = &str> {
        self.names.keys().map(|n| n.as_str()).chain(self.godot.class_ids.keys().copied())
    }

    pub fn godot_class(&self, name: &str) -> Option<ClassId> {
        self.godot.class_ids.get(name).copied()
    }

    pub fn parent(&self, id: ClassId) -> Option<ClassId> {
        self.script(id).map_or_else(|| self.godot.class(id).parent, |c| c.parent)
    }

    /// The class itself, its parent, the parent of that...
    pub fn line(&self, id: ClassId) -> impl Iterator<Item = ClassId> + '_ {
        // A circle can't be made on purpose, but half-linked classes are asked too.
        std::iter::successors(Some(id), |id| self.parent(*id)).take(self.classes.len() + 64)
    }

    /// The first of Godot's own classes a class is built on.
    pub fn parent_godot_class(&self, id: ClassId) -> Option<ClassId> {
        self.line(id).find(|c| self.script(*c).is_none())
    }

    /// Whether `id` is `base`, or built on it, or has promised it.
    pub fn is_built_on(&self, id: ClassId, base: ClassId) -> bool {
        self.line(id)
            .any(|c| c == base || self.script(c).is_some_and(|c| c.interfaces.iter().any(|i| *i != id && self.is_built_on(*i, base))))
    }

    pub fn is_godot_kind(&self, id: ClassId, name: &str) -> bool {
        self.godot_class(name).is_some_and(|base| self.is_built_on(id, base))
    }

    /// Whether an object can be destroyed while somebody still holds it.
    pub fn can_be_destroyed(&self, id: ClassId) -> bool {
        self.script(id).is_some_and(|c| c.is_interface) || !self.is_godot_kind(id, "RefCounted")
    }

    /// Classes from C#, or built on something that couldn't be found: any member could be there.
    pub fn is_open(&self, id: ClassId) -> bool {
        self.line(id).any(|c| self.script(c).is_some_and(|c| c.language == Language::CSharp))
    }

    pub fn member(&self, id: ClassId, name: &str) -> Option<Member> {
        for class in self.line(id) {
            let Some(script) = self.script(class) else {
                let (member, owner) = self.godot.member(class, name)?;
                return Some(from_godot(name, Some(owner), member));
            };
            if let Some(member) = script.members.get(name) {
                return Some(member.clone());
            }
            if let Some(member) = script.interfaces.iter().find_map(|i| self.member(*i, name)) {
                return Some(member);
            }
        }
        if self.script(id).is_some_and(|c| c.is_interface) {
            return self.member(self.godot_class("Object")?, name);
        }
        None
    }

    /// The names of all members of a class, for suggestions.
    pub fn member_names(&self, id: ClassId) -> Vec<String> {
        let mut out = Vec::new();
        for class in self.line(id) {
            match self.script(class) {
                Some(script) => out.extend(script.members.keys().cloned()),
                None => out.extend(self.godot.members(class).keys().map(|k| k.to_string())),
            }
        }
        out
    }

    /// The classes, from the child up, that write something in this state.
    pub fn state(&self, id: ClassId, name: &str) -> Vec<(ClassId, &State)> {
        let found = self.line(id).filter_map(|c| self.script(c).and_then(|s| s.states.iter().find(|s| s.name == name)).map(|s| (c, s)));
        found.collect()
    }

    /// Every state a class has, its parents' first.
    pub fn state_names(&self, id: ClassId) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        let line: Vec<ClassId> = self.line(id).collect();
        for state in line.iter().rev().filter_map(|c| self.script(*c)).flat_map(|c| &c.states) {
            if !out.contains(&state.name.as_str()) {
                out.push(&state.name);
            }
        }
        out
    }

    /// The class of the root of a scene.
    pub fn scene_class(&self, path: &str) -> Option<ClassId> {
        self.node_class(path, "")
    }

    /// The class of a node in a scene, looking into the scenes inside it.
    pub fn node_class(&self, scene: &str, node: &str) -> Option<ClassId> {
        let nodes = &self.project.scenes.get(scene)?.nodes;
        if let Some(found) = nodes.iter().find(|n| n.path == node) {
            let script = found.script.as_ref().and_then(|s| self.by_path.get(s)).copied();
            let class = || self.godot_class(found.class.as_deref()?);
            return script.or_else(|| self.node_class(found.scene.as_deref().filter(|s| *s != scene)?, "")).or_else(class);
        }
        // Inside a scene that this one has a copy of, or that it is built on.
        nodes.iter().find_map(|n| {
            let inner = n.scene.as_deref().filter(|s| *s != scene)?;
            let rest = if n.path.is_empty() { node } else { node.strip_prefix(&n.path)?.strip_prefix('/')? };
            self.node_class(inner, rest)
        })
    }

    /// Whether everything in a scene could be read. Imported models (`.glb`) and binary scenes can't.
    pub fn knows_scene(&self, scene: &str) -> bool {
        self.project
            .scenes
            .get(scene)
            .is_some_and(|s| s.nodes.iter().all(|n| n.scene.as_deref().is_none_or(|i| i != scene && self.knows_scene(i))))
    }

    // Types

    /// Works out a written type. Says what is wrong with it, once.
    pub fn resolve(&self, ty: &ast::TypeRef, place: Place, problems: &mut Problems) -> Type {
        match &ty.kind {
            ast::TypeKind::Missing => Type::Unknown,
            ast::TypeKind::List(item) => Type::list(self.resolve(item, place, problems)),
            ast::TypeKind::Nullable(inner) => self.resolve(inner, place, problems).nullable(),
            ast::TypeKind::Path(path, arguments) => {
                let given: Vec<Type> = arguments.iter().map(|a| self.resolve(a, place, problems)).collect();
                self.resolve_path(path, given, ty.span, place).unwrap_or_else(|message| {
                    if !message.is_empty() {
                        problems.add(place.file, Problem::error(ty.span, message));
                    }
                    Type::Unknown
                })
            }
        }
    }

    fn resolve_path(&self, path: &[ast::Name], given: Vec<Type>, span: Span, place: Place) -> Result<Type, String> {
        let name = path[0].text.as_str();
        if path.len() == 1 {
            let count = given.len();
            let function = |gives, parameters: &[Type]| {
                let signature = crate::types::Signature { parameters: parameters.to_vec(), needed: parameters.len(), gives };
                Ok(Type::Function(Rc::new(signature)))
            };
            match (name, given.as_slice()) {
                ("Dictionary", [key, value]) => return Ok(Type::dictionary(key.clone(), value.clone())),
                ("Dictionary", [_, ..]) => return Err("a Dictionary needs two types: Dictionary<string, int>".into()),
                ("Action", parameters) => return function(Type::Void, parameters),
                ("Func", [parameters @ .., gives]) => return function(gives.clone(), parameters),
                ("Func", []) => return Err("write what it gives back: Func<int>".into()),
                ("List" | "Array", [_]) => {
                    return Err(format!(
                        "write {}[]",
                        span.text(&self.project.sources[place.file].text).trim_end_matches('>').split('<').nth(1).unwrap_or("")
                    ));
                }
                _ if count > 0 => return Err(format!("{name} takes no types")),
                _ => {}
            }
        }
        let wrong_habit = match name {
            "String" => Some("string"),
            "Array" => Some("Variant[]"),
            "double" => Some("float"),
            "var" => Some("the type"),
            "GameObject" => Some("Node3D"),
            _ => None,
        };
        if let Some(right) = wrong_habit.filter(|_| path.len() == 1 && self.class_named(name, place.file).is_none()) {
            return Err(format!("write {right}"));
        }
        // The longest front that is a class: `Zombie.Kind`, or `Game.Map.Door` with its namespace.
        if let Some(ty) = self.type_named(name, place) {
            return path[1..].iter().try_fold(ty, |ty, part| match ty {
                Type::Class(class) => match self.member(class, &part.text) {
                    Some(Member { kind: MemberKind::Enum(e), .. }) => Ok(Type::Enum(e)),
                    _ => Err(format!("{} has no type \"{}\"", self.class_name(class), part.text)),
                },
                _ => Err(format!("{name} has no type \"{}\"", part.text)),
            });
        }
        let last = &path[path.len() - 1].text;
        if path.len() > 1
            && let Some(class) = self.class_named(last, place.file)
        {
            let namespace: Vec<&str> = path[..path.len() - 1].iter().map(|n| n.text.as_str()).collect();
            if self.namespace(class) == Some(namespace.join(".").as_str()) {
                return Ok(Type::Class(class));
            }
        }
        if name.is_empty() {
            return Err(String::new());
        }
        let known = self.class_names().chain(self.enum_names.keys().map(|k| k.as_str())).chain(self.godot.values.keys().copied());
        let hint = crate::source::closest(name, known).map(|k| format!(", did you mean {k}?")).unwrap_or_default();
        Err(format!("there is no type \"{name}\"{hint}"))
    }

    /// A type by one name, as seen from a place.
    pub fn type_named(&self, name: &str, place: Place) -> Option<Type> {
        let using = self
            .project
            .sources
            .get(place.file)
            .and_then(|s| s.parsed.file.usings.iter().find(|u| u.name.text == name && u.file.is_some()));
        if let Some(file) = using.and_then(|u| u.file.as_ref()) {
            return Some(self.by_path.get(&file.text).map_or(Type::Unknown, |c| Type::Class(*c)));
        }
        if let Some(Member { kind: MemberKind::Enum(e), .. }) = place.class.and_then(|c| self.member(c, name)) {
            return Some(Type::Enum(e));
        }
        // Enums of the main class can be used by the small ones below it.
        let main = self.project.sources.get(place.file).and_then(|s| self.by_path.get(&s.path));
        if let Some(Member { kind: MemberKind::Enum(e), .. }) = main.and_then(|c| self.script(*c)).and_then(|c| c.members.get(name)) {
            return Some(Type::Enum(*e));
        }
        if let Some(class) = self.class_named(name, place.file) {
            return Some(Type::Class(class));
        }
        if let Some(e) = self.enum_names.get(name) {
            return Some(Type::Enum(*e));
        }
        if name == "String" || name == "Array" || name == "void" {
            return None;
        }
        self.builtin(name)
    }

    pub fn namespace(&self, id: ClassId) -> Option<&str> {
        let class = self.script(id).filter(|c| c.language == Language::Ember)?;
        self.project.sources[class.file].parsed.file.namespace.as_ref().map(|n| n.text.as_str())
    }

    /// The type as Ember writes it.
    pub fn type_name(&self, ty: &Type) -> String {
        match ty {
            Type::Unknown => "something unknown".into(),
            Type::Void => "nothing".into(),
            Type::Null => "null".into(),
            Type::Bool => "bool".into(),
            Type::Int => "int".into(),
            Type::Float => "float".into(),
            Type::Text => "string".into(),
            Type::Variant => "Variant".into(),
            Type::Value(name) => (*name).into(),
            Type::Enum(id) => {
                let e = self.enumeration(*id);
                e.owner.map_or(e.name.clone(), |o| format!("{}.{}", self.class_name(o), e.name))
            }
            Type::Class(id) => self.class_name(*id).into(),
            Type::List(item) => format!("{}[]", self.type_name(item)),
            Type::Dictionary(pair) if **pair == (Type::Variant, Type::Variant) => "Dictionary".into(),
            Type::Dictionary(pair) => format!("Dictionary<{}, {}>", self.type_name(&pair.0), self.type_name(&pair.1)),
            Type::Function(signature) => {
                let mut types: Vec<String> = signature.parameters.iter().map(|p| self.type_name(p)).collect();
                let name = if signature.gives == Type::Void { "Action" } else { "Func" };
                if signature.gives != Type::Void {
                    types.push(self.type_name(&signature.gives));
                }
                if types.is_empty() { name.into() } else { format!("{name}<{}>", types.join(", ")) }
            }
            Type::Signal(_) => "signal".into(),
            Type::Nullable(inner) => format!("{}?", self.type_name(inner)),
            Type::Name(inner) => format!("type {}", self.type_name(inner)),
        }
    }

    /// "an int", "a string"
    pub fn a(&self, ty: &Type) -> String {
        let name = self.type_name(ty);
        match ty {
            Type::Unknown | Type::Void | Type::Null => name,
            Type::Name(_) => format!("a {name}"),
            _ if name.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']) => format!("an {name}"),
            _ => format!("a {name}"),
        }
    }
}

/// A value that reads the same in GDScript, wherever it's put.
fn plain_text(value: &ast::Value) -> Option<Rc<str>> {
    use ast::ValueKind::*;
    Some(match &value.kind {
        Int(n) => n.to_string().into(),
        Float(n) | Seconds(n) => format!("{n:?}").into(),
        Degrees(n) => format!("{:?}", n.to_radians()).into(),
        Bool(b) => b.to_string().into(),
        Text(text) => crate::emit::gdc::quoted(text).into(),
        Null => "null".into(),
        Prefix { operator: ast::Operator::Negative, value } => format!("-{}", plain_text(value)?).into(),
        _ => return None,
    })
}

fn godot_member(name: &str, owner: Option<ClassId>, kind: MemberKind, is_static: bool) -> Member {
    Member { name: name.to_string(), owner, kind, access: Access::Public, is_static, span: Span::default() }
}

pub fn from_godot(name: &str, owner: Option<ClassId>, member: &godot::Member) -> Member {
    let mut is_static = false;
    let kind = match member {
        godot::Member::Property { ty, readonly } => MemberKind::Field(Field {
            ty: ty.clone(),
            is_readonly: *readonly,
            is_late: false,
            is_export: false,
            has_setter: false,
            is_godot: true,
        }),
        godot::Member::Function(f) => {
            is_static = f.is_static;
            MemberKind::Function(Rc::new(Function {
                parameters: f.parameters.clone(),
                gives: f.gives.clone().unwrap_or(Type::Void),
                waits: false,
                is_abstract: false,
                is_open: f.is_open,
                is_const: f.is_const,
                callback: f.is_callback.then(|| name.to_string()),
                only_in_states: false,
            }))
        }
        godot::Member::Signal(parameters) => MemberKind::Signal(parameters.clone()),
        godot::Member::Constant(ty) => {
            is_static = true;
            MemberKind::Constant(ty.clone())
        }
        godot::Member::Enum(id) => {
            is_static = true;
            MemberKind::Enum(*id)
        }
    };
    godot_member(name, owner, kind, is_static)
}
