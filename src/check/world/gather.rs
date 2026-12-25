//! Reads every class of a project into the `World`: names first, then parents, then members.

use super::{Class, Enum, Field, Function, Language, Member, MemberKind, Place, RUNTIME, RUNTIME_CLASSES, State, World};
use crate::ast::{self, Access, MemberKind as Written, Small};
use crate::check::Problems;
use crate::godot::{self, Godot, LeftOut, Parameter};
use crate::project::gdscript::{self, Script};
use crate::project::{Project, Source};
use crate::source::{Problem, Span};
use crate::types::{ClassId, EnumId, Type};
use std::collections::HashMap;
use std::sync::Arc;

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
            loaded: HashMap::new(),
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

    pub(super) fn first_id(&self) -> u32 {
        self.godot.classes.len() as u32
    }

    fn next_id(&self) -> ClassId {
        ClassId(self.first_id() + self.classes.len() as u32)
    }

    fn script_mut(&mut self, id: ClassId) -> &mut Class {
        let index = (id.0 - self.first_id()) as usize;
        &mut self.classes[index]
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
                } else if self.classes[index].small.is_none() && self.script(found).is_some_and(|c| c.small.is_some() && c.file == file) {
                    let name = self.class_name(found);
                    problems.add(file, Problem::error(base.span, format!("give {name} a file of its own to build this class on it")));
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
        let loaded = |id: ClassId| self.loaded.get(&(id, first.to_string())).copied();
        let found = inner(from, first)
            .or_else(|| loaded(from))
            .or_else(|| script.outer.and_then(|o| inner(o, first).or_else(|| loaded(o))))
            .or_else(|| self.names.get(first).copied())
            .or_else(|| self.godot.class_ids.get(first).copied())?;
        rest.map_or(Some(found), |rest| inner(found, rest))
    }

    /// The scripts that others load under a name of their own.
    fn find_loaded(&mut self) {
        for index in 0..self.classes.len() {
            let id = ClassId(self.first_id() + index as u32);
            if self.classes[index].language != Language::GDScript {
                continue;
            }
            let files = self.script_source(id).map(|s| s.files).unwrap_or_default();
            for (name, path) in files {
                let folder = self.classes[index].path.rsplit_once('/').map_or("res:/", |(folder, _)| folder);
                let full = if path.starts_with("res://") { path } else { format!("{folder}/{path}") };
                if let Some(class) = self.by_path.get(&full) {
                    self.loaded.insert((id, name), *class);
                }
            }
        }
    }

    fn fill(&mut self, problems: &mut Problems) {
        self.find_loaded();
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
            let parameters = |list: &[gdscript::Parameter]| -> Arc<[Parameter]> {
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
                gdscript::MemberKind::Function { parameters: list, gives } => MemberKind::Function(Arc::new(Function {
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
    pub fn script_type(&self, text: Option<&str>, id: ClassId) -> Type {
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
    pub(super) fn builtin(&self, name: &str) -> Option<Type> {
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
                    let parameters = self.parameters("init", &function.parameters, place, problems);
                    if self.script_mut(id).constructor.replace(parameters).is_some() {
                        problems.add(file, Problem::error(function.name.span, "a class has one constructor: use default values"));
                    }
                }
                Written::State(state) => {
                    let mut members = HashMap::new();
                    for inner in &state.members {
                        let Some((name, kind)) = self.member_kind(&format!("{}_", state.name.text), inner, place, problems) else {
                            continue;
                        };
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
                    if let Some((name, kind)) = self.member_kind("", member, place, problems) {
                        self.add_member(id, member, name, kind, problems);
                    }
                }
            }
        }
    }

    /// `state` is what stands before the names of what is in a state, or empty.
    fn member_kind<'a>(
        &self,
        state: &str,
        member: &'a ast::Member,
        place: Place,
        problems: &mut Problems,
    ) -> Option<(&'a ast::Name, MemberKind)> {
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
            Written::Signal { name, parameters } => (name, MemberKind::Signal(self.parameters(&name.text, parameters, place, problems))),
            Written::Function(function) => {
                let gives = function.ty.as_ref().map_or(Type::Void, |t| self.resolve(t, place, problems));
                let parent = place.class.and_then(|c| self.parent_godot_class(c));
                let callback = parent.and_then(|p| self.godot.callback(p, &function.name.text)).map(|(name, _)| name);
                let function_kind = Function {
                    parameters: self.parameters(&format!("{state}{}", function.name.text), &function.parameters, place, problems),
                    gives,
                    waits: function.body.as_ref().is_some_and(crate::check::waits::body),
                    is_abstract: function.body.is_none(),
                    is_open: false,
                    is_const: false,
                    callback,
                    only_in_states: false,
                };
                (&function.name, MemberKind::Function(Arc::new(function_kind)))
            }
            _ => return None,
        })
    }

    /// `function` is what the code calls the function they belong to.
    fn parameters(&self, function: &str, list: &[ast::Parameter], place: Place, problems: &mut Problems) -> Arc<[Parameter]> {
        let class = place.class.filter(|c| self.script(*c).is_some_and(|c| !c.is_interface));
        let one = |p: &ast::Parameter| Parameter {
            name: p.name.text.as_str().into(),
            ty: self.resolve(&p.ty, place, problems),
            optional: p.default.is_some(),
            default: p.default.as_ref().and_then(|value| match plain_text(value) {
                Some(text) => Some(LeftOut::Text(text)),
                None => Some(LeftOut::Made(class?, format!("__default_{function}_{}", p.name.text).into())),
            }),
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
                    let function = Arc::new(Function { only_in_states: true, ..(**function).clone() });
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
}

/// A value that reads the same in GDScript, wherever it's put.
fn plain_text(value: &ast::Value) -> Option<Arc<str>> {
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

pub(super) fn godot_member(name: &str, owner: Option<ClassId>, kind: MemberKind, is_static: bool) -> Member {
    Member { name: name.to_string(), owner, kind, access: Access::Public, is_static, span: Span::default() }
}
