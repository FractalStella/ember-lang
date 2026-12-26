//! What every name in an Ember file means. Colours, tooltips, definitions, references and renames all start from here.

use crate::ast::*;
use crate::check::Checked;
use crate::check::notes::Use;
use crate::check::world::{Language, MemberKind as Found, Place, World, resolve_path};
use crate::project::settings::Settings;
use crate::source::Span;
use crate::types::{ClassId, EnumId, Type};
use crate::walk::{self, Part};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Thing {
    /// A variable or parameter, with the file it is in.
    Local(usize, Id),
    /// `state` when it is written inside one.
    Member {
        owner: ClassId,
        state: Option<String>,
        name: String,
    },
    /// The first class of its line that has the state.
    State {
        owner: ClassId,
        name: String,
    },
    Class(ClassId),
    Enum(EnumId),
    EnumValue(EnumId, String),
    Namespace(String),
    /// int, string, Vector3
    ValueType(String),
    /// `size` of a list or `x` of a vector, with Godot's name for what has it.
    ValueMember {
        of: String,
        name: String,
    },
    Global(String),
    Autoload(String),
    Singleton(String),
    /// Something of Ember itself: `find`, `where`, `state`
    Ember(String),
    /// With the scene and the path in it.
    Node {
        scene: String,
        path: String,
    },
    File(String),
    Input(String),
    Group(String),
}

/// One place where a name is written.
#[derive(Clone, Debug)]
pub struct Named {
    pub span: Span,
    pub thing: Thing,
    pub is_definition: bool,
    /// The value it is, to ask the checker for its type. For a variable's definition, the variable.
    pub id: Option<Id>,
}

/// Every name in a file, in the order written.
pub fn read(checked: &Checked, file: usize) -> Vec<Named> {
    let tree = &checked.world.project.sources[file].parsed.file;
    let mut reader = Reader { checked, world: &checked.world, file, class: None, state: None, out: Vec::new() };
    for using in &tree.usings {
        match &using.file {
            Some(path) => {
                let class = reader.world.by_path.get(&path.text);
                class.iter().for_each(|c| reader.add(&using.name, Thing::Class(**c)));
                reader.add_at(inside_quotes(path.span), Thing::File(path.text.clone()));
            }
            None => reader.add(&using.name, Thing::Namespace(using.name.text.clone())),
        }
    }
    if let Some(name) = &tree.namespace {
        reader.define(name, Thing::Namespace(name.text.clone()), None);
    }
    for (id, class) in reader.world.scripts().filter(|(_, c)| c.language == Language::Ember && c.file == file) {
        reader.class = Some(id);
        if let Some(written) = reader.world.written(id) {
            reader.define(&written.name, Thing::Class(id), None);
            written.bases.iter().for_each(|b| reader.ty(b));
            reader.tags(&written.tags);
            reader.members(&written.members);
        }
        debug_assert!(!class.path.is_empty());
    }
    reader.class = None;
    for small in &tree.small {
        if let Small::Enum(e) = small
            && let Some(id) = reader.world.enum_names.get(&e.name.text).copied()
        {
            reader.enumeration(e, id);
        }
    }
    let mut out = reader.out;
    out.retain(|n| n.span.end > n.span.start);
    out.sort_by_key(|n| (n.span.start, n.span.end));
    out.dedup_by(|b, a| a.span == b.span && a.thing == b.thing);
    out
}

/// What a text given to a function names, by the function's name and the place of the text in the call.
pub fn text_meaning(function: &str, place: usize) -> Option<fn(String) -> Thing> {
    let is_first = place == 0;
    Some(match function {
        "is_action_pressed" | "is_action_just_pressed" | "is_action_just_released" | "is_action_released" | "is_action" if is_first => {
            Thing::Input
        }
        "get_action_strength" | "get_action_raw_strength" | "action_press" | "action_release" | "has_action" if is_first => Thing::Input,
        "action_get_events" | "action_add_event" | "action_erase_events" | "event_is_action" if is_first => Thing::Input,
        "get_axis" if place < 2 => Thing::Input,
        "get_vector" if place < 4 => Thing::Input,
        "is_in_group" | "add_to_group" | "remove_from_group" | "get_nodes_in_group" | "get_first_node_in_group" if is_first => Thing::Group,
        "call_group" | "set_group" | "notify_group" | "has_group" | "get_node_count_in_group" if is_first => Thing::Group,
        "load" | "preload" | "change_scene_to_file" if is_first => Thing::File,
        _ => return None,
    })
}

/// The groups of a project: those of its settings and scenes.
pub fn groups(world: &World) -> Vec<String> {
    let Settings { groups, .. } = &world.project.settings;
    let in_scenes = world.project.scenes.values().flat_map(|s| &s.nodes).flat_map(|n| &n.groups);
    let mut out: Vec<String> = groups.iter().chain(in_scenes).cloned().collect();
    out.sort();
    out.dedup();
    out
}

pub fn inside_quotes(span: Span) -> Span {
    Span { start: span.start + 1, end: span.end.saturating_sub(1).max(span.start + 1) }
}

/// Godot's name for what has the members of a type.
pub fn value_name(world: &World, ty: &Type) -> String {
    match ty.solid() {
        Type::Text => "String".into(),
        Type::List(_) => "Array".into(),
        Type::Dictionary(_) => "Dictionary".into(),
        Type::Signal(_) => "Signal".into(),
        Type::Function(_) => "Callable".into(),
        Type::Name(inner) => value_name(world, &inner),
        solid => world.type_name(&solid),
    }
}

/// The parameters of a function as written, for the names of arguments.
pub fn written_parameters<'p>(world: &World<'p>, owner: ClassId, name: &str) -> Option<&'p [Parameter]> {
    let states = world.script(owner)?.states.iter().map(|s| Some(s.name.as_str()));
    std::iter::once(None).chain(states).flat_map(|state| world.written_members(owner, state)).find_map(|m| match &m.kind {
        MemberKind::Function(f) if f.name.text == name => Some(f.parameters.as_slice()),
        MemberKind::Signal { name: signal, parameters } if signal.text == name => Some(parameters.as_slice()),
        _ => None,
    })
}

/// The parameters of the constructor of a class, or the one it gets from its parent, with the class that has it.
pub fn constructor<'p>(world: &World<'p>, class: ClassId) -> Option<(ClassId, &'p [Parameter])> {
    world.line(class).find_map(|c| {
        world.written_members(c, None).into_iter().find_map(|m| match &m.kind {
            MemberKind::Constructor { function, .. } => Some((c, function.parameters.as_slice())),
            _ => None,
        })
    })
}

struct Reader<'a, 'p> {
    checked: &'a Checked<'p>,
    world: &'a World<'p>,
    file: usize,
    class: Option<ClassId>,
    state: Option<String>,
    out: Vec<Named>,
}

impl<'p> Reader<'_, 'p> {
    fn add_at(&mut self, span: Span, thing: Thing) {
        self.out.push(Named { span, thing, is_definition: false, id: None });
    }

    fn add(&mut self, name: &Name, thing: Thing) {
        self.add_at(name.span, thing);
    }

    fn define(&mut self, name: &Name, thing: Thing, id: Option<Id>) {
        if !name.text.is_empty() {
            self.out.push(Named { span: name.span, thing, is_definition: true, id });
        }
    }

    fn variable(&mut self, name: &Name, id: Id) {
        self.define(name, Thing::Local(self.file, id), Some(id));
    }

    // Classes

    fn members(&mut self, members: &'p [Member]) {
        members.iter().for_each(|m| self.member(m));
    }

    fn member(&mut self, member: &'p Member) {
        self.tags(&member.tags);
        let Some(owner) = self.class else { return };
        let own = |name: &Name, state: &Option<String>| Thing::Member { owner, state: state.clone(), name: name.text.clone() };
        match &member.kind {
            MemberKind::Field(field) => {
                self.define(&field.name, own(&field.name, &self.state), None);
                self.ty(&field.ty);
                field.value.iter().for_each(|v| self.value(v));
                self.stays(field.stays.as_deref());
                field.get.iter().chain(field.set.iter().map(|s| &s.body)).for_each(|b| self.body(b));
            }
            MemberKind::Function(function) => {
                self.define(&function.name, own(&function.name, &self.state), None);
                self.function(function);
            }
            MemberKind::Constructor { function, base } => {
                self.add(&function.name, Thing::Class(owner));
                self.function(function);
                let parent = self.world.parent(owner);
                for argument in base.iter().flatten() {
                    self.argument_name(argument, parent.and_then(|p| constructor(self.world, p)));
                    self.value(&argument.value);
                }
            }
            MemberKind::Signal { name, parameters } => {
                self.define(name, own(name, &None), None);
                self.parameters(parameters);
            }
            MemberKind::Enum(e) => {
                let found = self.world.script(owner).and_then(|c| c.members.get(&e.name.text)).map(|m| &m.kind);
                if let Some(Found::Enum(id)) = found {
                    self.enumeration(e, *id);
                }
            }
            MemberKind::State(state) => {
                let thing = self.state_named(&state.name.text);
                self.define(&state.name, thing, None);
                self.state = Some(state.name.text.clone());
                self.members(&state.members);
                self.state = None;
            }
            MemberKind::When(when) => {
                self.value(&when.source);
                when.names.iter().for_each(|(id, name)| self.variable(name, *id));
                self.body(&when.body);
            }
            MemberKind::Timed(statement) => self.statement(statement),
        }
    }

    fn state_named(&self, name: &str) -> Thing {
        let class = self.class.expect("only asked inside a class");
        let owner = self.world.state(class, name).last().map_or(class, |(owner, _)| *owner);
        Thing::State { owner, name: name.to_string() }
    }

    fn enumeration(&mut self, e: &'p Enum, id: EnumId) {
        self.define(&e.name, Thing::Enum(id), None);
        for (name, value) in &e.values {
            self.define(name, Thing::EnumValue(id, name.text.clone()), None);
            value.iter().for_each(|v| self.value(v));
        }
    }

    fn function(&mut self, function: &'p Function) {
        function.ty.iter().for_each(|t| self.ty(t));
        self.parameters(&function.parameters);
        function.body.iter().for_each(|b| self.body(b));
    }

    fn parameters(&mut self, parameters: &'p [Parameter]) {
        for parameter in parameters {
            self.ty(&parameter.ty);
            self.variable(&parameter.name, parameter.id);
            parameter.default.iter().for_each(|v| self.value(v));
        }
    }

    fn tags(&mut self, tags: &'p [Tag]) {
        for tag in tags {
            self.add(&tag.name, Thing::Ember(format!("[{}]", tag.name.text)));
            tag.arguments.iter().for_each(|a| self.value(&a.value));
        }
    }

    // Types

    fn ty(&mut self, ty: &TypeRef) {
        let (path, arguments) = match &ty.kind {
            TypeKind::Path(path, arguments) => (path, arguments),
            TypeKind::List(inner) | TypeKind::Nullable(inner) => return self.ty(inner),
            TypeKind::Missing => return,
        };
        arguments.iter().for_each(|a| self.ty(a));
        let place = Place { file: self.file, class: self.class };
        let first = &path[0];
        if let Some(found) = self.world.type_named(&first.text, place) {
            self.type_name(first, &found);
            let mut class = found.class();
            for part in &path[1..] {
                let Some(Found::Enum(id)) = class.take().and_then(|c| self.world.member(c, &part.text)).map(|m| m.kind) else { return };
                self.add(part, Thing::Enum(id));
            }
        } else if matches!(first.text.as_str(), "Action" | "Func") {
            self.add(first, Thing::ValueType(first.text.clone()));
        } else if let Some(class) = self.world.class_named(&path[path.len() - 1].text, self.file).filter(|_| path.len() > 1) {
            let before = &path[..path.len() - 1];
            let text = before.iter().map(|n| n.text.as_str()).collect::<Vec<_>>().join(".");
            self.add_at(first.span.to(before[before.len() - 1].span), Thing::Namespace(text));
            self.add(&path[path.len() - 1], Thing::Class(class));
        }
    }

    fn type_name(&mut self, name: &Name, ty: &Type) {
        let thing = match ty {
            Type::Class(id) => Thing::Class(*id),
            Type::Enum(id) => Thing::Enum(*id),
            Type::Unknown => return,
            _ => Thing::ValueType(name.text.clone()),
        };
        self.add(name, thing);
    }

    // Code

    fn stays(&mut self, stays: Option<&'p Stays>) {
        for value in stays.iter().flat_map(|s| [&s.low, &s.high]) {
            self.value(value);
        }
    }

    fn body(&mut self, body: &'p Body) {
        walk::body(body, &mut |part| self.part(part));
    }

    fn statement(&mut self, statement: &'p Statement) {
        walk::statement(statement, &mut |part| self.part(part));
    }

    fn value(&mut self, value: &'p Value) {
        walk::value(value, &mut |part| self.part(part));
    }

    fn part(&mut self, part: Part<'p>) -> bool {
        match part {
            Part::Statement(statement) => match &statement.kind {
                StatementKind::Variable(variable) => {
                    variable.ty.iter().for_each(|t| self.ty(t));
                    self.variable(&variable.name, variable.id);
                }
                StatementKind::For { variables, .. } => self.parameters(variables),
                StatementKind::Go(name) if self.class.is_some() => {
                    let thing = self.state_named(&name.text);
                    self.add(name, thing);
                }
                StatementKind::Tween(tween) => tween.with.iter().for_each(|w| self.add(w, Thing::Ember(w.text.clone()))),
                _ => {}
            },
            Part::Value(value) => self.value_names(value),
        }
        true
    }

    fn value_names(&mut self, value: &'p Value) {
        match &value.kind {
            ValueKind::Name(_) => self.used(value, value.span, None),
            ValueKind::Member { target, name, .. } => self.used(value, name.span, Some(target)),
            ValueKind::Node { path, unique } => self.node(value.span, path, *unique),
            ValueKind::Is { ty, .. } | ValueKind::As { ty, .. } => self.ty(ty),
            ValueKind::AwaitTween(tween) => tween.with.iter().for_each(|w| self.add(w, Thing::Ember(w.text.clone()))),
            ValueKind::Lambda { parameters, types, .. } => {
                parameters.iter().for_each(|(id, name)| self.variable(name, *id));
                types.iter().flatten().for_each(|ty| self.ty(ty));
            }
            ValueKind::New { ty, arguments, fields } => {
                self.ty(ty);
                let Some(class) = self.checked.notes[self.file].ty(value.id).class() else { return };
                arguments.iter().for_each(|a| self.argument_name(a, constructor(self.world, class)));
                for (name, _) in fields {
                    if let Some(owner) = self.world.member(class, &name.text).and_then(|m| m.owner) {
                        self.add(name, Thing::Member { owner, state: None, name: name.text.clone() });
                    }
                }
            }
            ValueKind::Call { function, arguments } => {
                let name = match &function.kind {
                    ValueKind::Name(name) => name,
                    ValueKind::Member { name, .. } => &name.text,
                    _ => return,
                };
                for (place, argument) in arguments.iter().enumerate() {
                    if let (Some(make), ValueKind::Text(text)) = (text_meaning(name, place), &argument.value.kind) {
                        self.add_at(inside_quotes(argument.value.span), make(text.clone()));
                    }
                }
                if let Some(Use::Member { member, .. }) = self.checked.notes[self.file].uses.get(&function.id)
                    && let Some(owner) = member.owner
                {
                    let written = written_parameters(self.world, owner, &member.name).map(|p| (owner, p));
                    arguments.iter().for_each(|a| self.argument_name(a, written));
                }
            }
            _ => {}
        }
    }

    /// `amount` in `hit(amount: 5)`
    fn argument_name(&mut self, argument: &Argument, written: Option<(ClassId, &[Parameter])>) {
        let (Some(name), Some((owner, parameters))) = (&argument.name, written) else { return };
        let file = self.world.script(owner).map_or(self.file, |c| c.file);
        if let Some(parameter) = parameters.iter().find(|p| p.name.text == name.text) {
            self.add(name, Thing::Local(file, parameter.id));
        }
    }

    fn node(&mut self, span: Span, path: &str, unique: bool) {
        let Some(class) = self.class else { return };
        let found = self.world.scenes_with(class).into_iter().find_map(|(scene, at)| {
            let target = if unique { self.world.unique_node(&scene, path)? } else { resolve_path(&at, path)? };
            self.world.node_class(&scene, &target)?;
            Some(Thing::Node { scene, path: target })
        });
        found.into_iter().for_each(|thing| self.add_at(span, thing));
    }

    fn used(&mut self, value: &Value, span: Span, target: Option<&Value>) {
        let notes = &self.checked.notes[self.file];
        let Some(found) = notes.uses.get(&value.id) else { return };
        let text = span.text(&self.world.project.sources[self.file].text).to_string();
        let thing = match found {
            Use::Local(id) => Thing::Local(self.file, *id),
            Use::Member { member, state } => match (&member.kind, member.owner) {
                (Found::Enum(id), _) => Thing::Enum(*id),
                (_, Some(owner)) => Thing::Member { owner, state: state.clone(), name: member.name.clone() },
                (_, None) => Thing::Global(text),
            },
            Use::ValueMember => {
                let Some(ty) = target.map(|t| notes.ty(t.id).solid()) else { return };
                match &ty {
                    Type::Name(inner) if matches!(**inner, Type::Enum(_)) => {
                        let Type::Enum(id) = **inner else { return };
                        Thing::EnumValue(id, text)
                    }
                    _ => Thing::ValueMember { of: value_name(self.world, &ty), name: text },
                }
            }
            Use::State(name) => {
                let of = target.and_then(|t| match notes.ty(t.id) {
                    Type::Name(inner) => inner.class(),
                    _ => None,
                });
                let Some(class) = of.or(self.class) else { return };
                let owner = self.world.state(class, name).last().map_or(class, |(owner, _)| *owner);
                Thing::State { owner, name: name.clone() }
            }
            Use::CurrentState => Thing::Ember("state".into()),
            Use::Type(ty) => {
                let name = Name { text, span };
                return self.type_name(&name, ty);
            }
            Use::Autoload(name) => Thing::Autoload(name.clone()),
            Use::Singleton(name) => Thing::Singleton(name.clone()),
            Use::Global(name) => Thing::Global(name.clone()),
            Use::Special(name) => Thing::Ember(name.to_string()),
        };
        self.out.push(Named { span, thing, is_definition: false, id: Some(value.id) });
    }
}
