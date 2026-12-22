//! Files, classes, fields and functions.

use super::names::{has_global_name, word};
use super::value::unstable;
use super::{Leave, Maker, RUNTIME_PATH, gdc};
use crate::ast::*;
use crate::check::notes::Use;
use crate::check::world::MemberKind as Kind;
use crate::check::{flow, waits};
use crate::godot::LeftOut;
use crate::types::{ClassId, Type};
use crate::walk::{self, Part};

/// What the code of a field has to look after.
pub(super) struct Property {
    /// What the field is called in the code.
    pub name: String,
    /// Its `set` uses nodes, so it runs again once they are there.
    pub waits_for_ready: bool,
    /// Another field stays between limits that this one is part of.
    pub is_limit: bool,
    /// Looks at its own limits each time it's read, because nothing says when they change.
    pub reads_limits: bool,
    /// Can be filled without running the user's `set`.
    pub is_raw: bool,
}

/// The variable that says: the next value goes in as it is.
pub(super) fn raw_flag(name: &str) -> String {
    format!("__raw_{name}")
}

/// Whether a small function inside a `set` fills the field itself. GDScript would run `set` again for that.
fn writes_later(body: &Body, field: &str) -> bool {
    let mut found = false;
    walk::body(body, &mut |part| {
        let is_later = walk::runs_later(part);
        let changed = |visit: &mut dyn FnMut(Part) -> bool| match part {
            Part::Statement(s) => walk::statement(s, visit),
            Part::Value(v) => walk::value(v, visit),
        };
        found |= is_later && flow::changed_in(|visit| changed(visit)).contains(field);
        !found
    });
    found
}

impl<'p> Maker<'_, 'p> {
    /// The whole file: its main class directly, the small ones inside it.
    pub(super) fn file(&mut self) {
        let world = self.world;
        let source = &world.project.sources[self.file];
        let classes: Vec<ClassId> = world.scripts().filter(|(_, c)| c.file == self.file).map(|(id, _)| id).collect();
        let ((), lines) = self.apart(|m| {
            for small in &source.parsed.file.small {
                if let Small::Enum(e) = small {
                    m.enumeration(e);
                }
            }
            for id in classes {
                let class = world.script(id).expect("it came from the list of scripts");
                let written = world.written(id).expect("an Ember class has its source");
                m.class = id;
                m.quietly_at(written.name.span);
                if class.small.is_none() {
                    m.members(id, written);
                } else if !class.is_interface {
                    let parent = m.parent_ref(id);
                    if class.is_abstract {
                        m.push("@abstract");
                    }
                    m.push(format!("class {} extends {parent}:", class.name));
                    m.body_lines(|m| m.members(id, written));
                }
            }
        });
        self.header();
        self.append(lines, 0);
        (self.line, self.is_quiet) = (1, true);
        for (ty, name) in std::mem::take(&mut self.boxes) {
            self.push(format!("class {name}:"));
            self.deeper(|m| {
                m.push(format!("var v: {ty}"));
                m.push(format!("func _init(start: {ty}) -> void:"));
                m.deeper(|m| m.push("v = start"));
            });
        }
    }

    /// What stands above everything in a script.
    fn header(&mut self) {
        let world = self.world;
        let source = &world.project.sources[self.file];
        (self.line, self.is_quiet) = (1, true);
        let main = source.parsed.file.main.as_ref();
        let id = world.by_path.get(&source.path).copied();
        let mut parent = "RefCounted".to_string();
        if let (Some(main), Some(id)) = (main, id) {
            self.quietly_at(main.name.span);
            self.class = id;
            for tag in &main.tags {
                match (tag.name.text.as_str(), tag.arguments.first().map(|a| &a.value.kind)) {
                    ("Tool", _) => self.push("@tool"),
                    ("Icon", Some(ValueKind::Text(path))) => self.push(format!("@icon({})", gdc::quoted(path))),
                    _ => {}
                }
            }
            if main.is_abstract {
                self.push("@abstract");
            }
            if has_global_name(world, id) && !main.is_interface {
                self.push(format!("class_name {}", main.name.text));
            }
            if !main.is_interface {
                parent = self.parent_ref(id);
            }
        }
        self.push(format!("extends {parent}"));
        let runtime = self.runtime();
        self.push(format!("const {runtime} := preload(\"{RUNTIME_PATH}\")"));
        for (path, name) in std::mem::take(&mut self.files) {
            self.push(format!("const {name} := preload({})", gdc::quoted(&path)));
        }
    }

    /// The parent as `extends` wants it: by path when it has no name of its own.
    fn parent_ref(&mut self, id: ClassId) -> String {
        let world = self.world;
        let Some(parent) = world.parent(id) else { return "RefCounted".into() };
        let Some(script) = world.script(parent) else { return world.class_name(parent).into() };
        let path = gdc::quoted(&script.path);
        match script.small {
            Some(_) if script.file == self.file => script.name.clone(),
            Some(_) => format!("{path}.{}", script.name),
            None if script.outer.is_none() && self.class_ref(parent) != script.name => path,
            None => self.class_ref(parent),
        }
    }

    fn members(&mut self, id: ClassId, written: &'p Class) {
        if written.is_interface {
            return;
        }
        let of = |kind: fn(&MemberKind) -> bool| written.members.iter().filter(move |m| kind(&m.kind));
        for member in of(|k| matches!(k, MemberKind::Enum(_))) {
            if let MemberKind::Enum(e) = &member.kind {
                self.enumeration(e);
            }
        }
        for member in of(|k| matches!(k, MemberKind::Signal { .. })) {
            let (MemberKind::Signal { name, .. }, Some(Kind::Signal(parameters))) = (&member.kind, self.kind_of(member)) else { continue };
            self.at(member.span);
            let shown: Vec<String> = parameters.iter().map(|p| format!("{}: {}", word(&p.name), self.type_ref(&p.ty))).collect();
            self.push(format!("signal {}({})", word(&name.text), shown.join(", ")));
        }
        self.quietly_at(written.name.span);
        self.helpers(id);
        for member in &written.members {
            if let MemberKind::Field(field) = &member.kind {
                self.field(id, member, field);
            }
        }
        for member in &written.members {
            self.at(member.span);
            match &member.kind {
                MemberKind::Function(function) => self.class_function(id, member, function),
                MemberKind::Constructor { function, base } => self.constructor(id, function, base.as_deref()),
                _ => {}
            }
        }
        self.states(id, written);
        self.setup(id, written);
        self.after_limits(id, written);
    }

    fn kind_of(&self, member: &Member) -> Option<Kind> {
        let name = match &member.kind {
            MemberKind::Field(f) => &f.name.text,
            MemberKind::Function(f) => &f.name.text,
            MemberKind::Signal { name, .. } => &name.text,
            _ => return None,
        };
        let class = self.world.script(self.class)?;
        let members = match &self.state {
            Some(state) => &class.states.iter().find(|s| s.name == *state)?.members,
            None => &class.members,
        };
        members.get(name).map(|m| m.kind.clone())
    }

    /// Whether a class of the project this one is built on is in a set.
    pub(super) fn has_above(&self, id: ClassId, test: impl Fn(ClassId) -> bool) -> bool {
        self.world.line(id).skip(1).any(test)
    }

    /// What a class needs besides its own members: its clock, its place on the lists of `find`, the marks of its interfaces.
    fn helpers(&mut self, id: ClassId) {
        let world = self.world;
        let plan = self.plan;
        let runtime = self.runtime();
        if plan.clocks.contains(&id) && !self.has_above(id, |c| plan.clocks.contains(&c)) {
            self.push(format!("var __clock := {runtime}.Clock.new(self)"));
        }
        let mut lists: Vec<ClassId> = plan.found.iter().copied().filter(|f| world.is_built_on(id, *f)).collect();
        lists.sort_unstable();
        for list in lists {
            let is_ember = world.script(list).is_some_and(|c| c.language == crate::check::world::Language::Ember);
            if is_ember && !self.has_above(id, |c| world.is_built_on(c, list)) {
                let group = self.group(list);
                let name = world.class_name(list);
                self.push(format!("var __listed_{name}: bool = {runtime}.listed(self, {group})"));
            }
        }
        let mut interfaces = world.script(id).map(|c| c.interfaces.clone()).unwrap_or_default();
        let mut seen = Vec::new();
        while let Some(interface) = interfaces.pop() {
            if seen.contains(&interface) {
                continue;
            }
            seen.push(interface);
            interfaces.extend(world.script(interface).map(|c| c.interfaces.clone()).unwrap_or_default());
            let marker = self.marker(interface);
            self.push(format!("func {marker}() -> void:"));
            self.deeper(|m| m.push("pass"));
        }
    }

    fn enumeration(&mut self, e: &Enum) {
        self.at(e.name.span);
        let mut values = Vec::new();
        for (name, value) in &e.values {
            let code = value.as_ref().map(|v| format!(" = {}", self.fitted(v).text)).unwrap_or_default();
            values.push(format!("{}{code}", word(&name.text)));
        }
        self.push(format!("enum {} {{ {} }}", word(&e.name.text), values.join(", ")));
    }

    // Fields

    fn field(&mut self, id: ClassId, member: &Member, field: &'p Field) {
        self.at(member.span);
        let Some(ty) = self.notes.locals.get(&field.id).map(|l| l.ty.clone()) else { return };
        let name = word(&field.name.text);
        let written = self.type_ref(&ty);
        let modifiers = &member.modifiers;
        let is_ready = self.notes.ready.contains(&field.id) && self.world.is_godot_kind(id, "Node");
        let start = match (modifiers.is_const, modifiers.is_static, is_ready) {
            (true, ..) => "const",
            (_, true, _) => "static var",
            (_, _, true) => "@onready var",
            _ => "var",
        };
        let value = self.field_value(field, &ty, modifiers.is_static || modifiers.is_const);
        let value = value.map(|v| format!(" = {v}")).unwrap_or_default();
        let property = Property {
            name: name.clone(),
            waits_for_ready: field.set.as_ref().is_some_and(|s| self.set_needs_ready(id, &s.body)) && !modifiers.is_static,
            is_limit: self.plan.limits.contains(&(id, field.name.text.clone())),
            reads_limits: self.has_distant_limit(id, field, modifiers.is_static),
            is_raw: field.set.as_ref().is_some_and(|s| writes_later(&s.body, &field.name.text)),
        };
        if property.waits_for_ready {
            self.push(format!("var __late_{} := false", field.name.text));
        }
        if property.is_raw {
            self.push(format!("{}var {} := false", if modifiers.is_static { "static " } else { "" }, raw_flag(&name)));
        }
        // They belong to the line right below them.
        for tag in &member.tags {
            self.tag(tag, field, &ty);
        }
        self.is_static = modifiers.is_static;
        self.property(&format!("{start} {name}: {written}{value}"), id, field, &ty, &property);
        self.is_static = false;
    }

    /// A variable with the `set` and `get` that it needs.
    pub(super) fn property(&mut self, line: &str, id: ClassId, field: &Field, ty: &Type, property: &Property) {
        let has_setter = field.set.is_some() || field.stays.is_some() || property.is_limit;
        let has_getter = field.get.is_some() || property.reads_limits;
        if !has_setter && !has_getter {
            return self.push(line);
        }
        self.push(format!("{line}:"));
        self.is_quiet = true;
        self.deeper(|m| {
            if has_setter {
                m.setter(id, field, ty, property);
            }
            if has_getter {
                m.push("get:");
                m.accessor(format!("get {}", field.name.text), Leave::Value(ty.clone()), |m| {
                    let name = &property.name;
                    if property.reads_limits {
                        let code = m.clamped(field, ty, name);
                        m.push(format!("{name} = {code}"));
                    }
                    match &field.get {
                        Some(get) => m.body(get),
                        None => m.push(format!("return {name}")),
                    }
                });
            }
        });
    }

    /// Whether a limit is a static field that can't tell this one when it changes.
    fn has_distant_limit(&self, id: ClassId, field: &Field, is_static: bool) -> bool {
        let mut found = false;
        for limit in field.stays.iter().flat_map(|s| [&s.low, &s.high]) {
            walk::value(limit, &mut |part| {
                if let Part::Value(v) = part
                    && let Some(Use::Member { member, .. }) = self.notes.uses.get(&v.id)
                {
                    found |= member.is_static && matches!(member.kind, Kind::Field(_)) && !(is_static && member.owner == Some(id));
                }
                true
            });
        }
        found
    }

    fn accessor(&mut self, function: String, leave: Leave, make: impl FnOnce(&mut Self)) {
        self.function = function;
        self.leave = leave;
        self.safe.clear();
        self.watches_state = false;
        self.body_lines(|m| {
            make(m);
            m.close();
        });
        self.function.clear();
        self.leave = Leave::Nothing;
    }

    /// The starting value of a field as code. One that needs lines of its own gets a function.
    fn field_value(&mut self, field: &Field, ty: &Type, is_static: bool) -> Option<String> {
        let Some(value) = &field.value else {
            return matches!(ty, Type::Enum(_)).then(|| self.start_value(ty));
        };
        let indent = self.indent;
        let ((code, _), lines) = self.apart(|m| {
            m.indent = 1;
            m.leave = Leave::Value(ty.clone());
            let mut code = m.first_value(value, ty).text;
            if let Some(stays) = &field.stays {
                let known = |v: &Value| flow::constant(v);
                let is_inside =
                    matches!((known(value), known(&stays.low), known(&stays.high)), (Some(v), Some(l), Some(h)) if v >= l && v <= h);
                if !is_inside {
                    code = m.clamped(field, ty, &code);
                }
            }
            (code, ())
        });
        self.indent = indent;
        self.leave = Leave::Nothing;
        self.safe.clear();
        if lines.is_empty() {
            return Some(code);
        }
        let name = format!("__start_{}_{}", self.world.class_name(self.class), field.name.text);
        let written = self.type_ref(ty);
        self.push(format!("{}func {name}() -> {written}:", if is_static { "static " } else { "" }));
        // The field that calls it is the step.
        let start = self.out.len();
        self.append(lines, indent);
        self.quiet_since(start);
        self.deeper(|m| m.push(format!("return {code}")));
        Some(format!("{name}()"))
    }

    fn clamped(&mut self, field: &Field, ty: &Type, code: &str) -> String {
        let Some(stays) = &field.stays else { return code.to_string() };
        let limits = self.in_order(&[&stays.low, &stays.high]);
        format!("{}({code}, {}, {})", if *ty == Type::Int { "clampi" } else { "clampf" }, limits[0].text, limits[1].text)
    }

    fn setter(&mut self, id: ClassId, field: &Field, ty: &Type, property: &Property) {
        let name = &property.name;
        // `value` belongs to the user's code in the block, and may be shared like any other variable.
        let (parameter, boxed) = match &field.set {
            Some(set) => self.parameter(set.id),
            None => ("value".to_string(), None),
        };
        let parameter = parameter.split(':').next().unwrap_or("value").to_string();
        self.push(format!("set({parameter}):"));
        self.accessor(format!("set {}", field.name.text), Leave::Nothing, |m| {
            if field.stays.is_some() {
                let code = m.clamped(field, ty, &parameter);
                m.push(format!("{parameter} = {code}"));
            }
            if property.is_raw {
                m.push(format!("if {}:", raw_flag(name)));
                m.deeper(|m| {
                    m.push(format!("{} = false", raw_flag(name)));
                    m.push(format!("{name} = {parameter}"));
                    m.push("return");
                });
            }
            if property.waits_for_ready {
                // The inspector fills this before the nodes are there: it's done again just before ready().
                m.push(format!("if not __ready_{}:", m.world.class_name(id)));
                m.deeper(|m| {
                    m.push(format!("{name} = {parameter}"));
                    m.push(format!("__late_{} = true", field.name.text));
                    m.push("return");
                });
            }
            boxed.into_iter().for_each(|b| m.push(b));
            match &field.set {
                Some(set) => m.body(&set.body),
                None => m.push(format!("{name} = {parameter}")),
            }
            if property.is_limit {
                m.push(format!("__after_{}()", field.name.text));
            }
        });
    }

    /// Whether a `set` block uses something that is only filled just before `ready()`.
    fn set_needs_ready(&self, id: ClassId, body: &Body) -> bool {
        if !self.world.is_godot_kind(id, "Node") {
            return false;
        }
        let mut found = false;
        walk::body(body, &mut |part| {
            if let Part::Value(v) = part {
                found |= matches!(v.kind, ValueKind::Node { .. });
                if let Some(Use::Member { member, .. }) = self.notes.uses.get(&v.id) {
                    let owner = member.owner.and_then(|o| self.world.script(o));
                    found |= match &member.kind {
                        // It may use nodes itself, or ask where this one is in the scene.
                        Kind::Function(_) => true,
                        Kind::Field(_) => owner.is_some_and(|_| self.is_filled_late(member.owner, &member.name)),
                        _ => false,
                    };
                }
            }
            !found
        });
        found
    }

    fn is_filled_late(&self, owner: Option<ClassId>, name: &str) -> bool {
        let Some(owner) = owner else { return false };
        self.world.written_members(owner, None).iter().any(|m| match &m.kind {
            MemberKind::Field(f) if f.name.text == name => {
                let mut has_node = m.tags.iter().any(|t| t.name.text == "OnReady");
                f.value.iter().for_each(|v| {
                    walk::value(v, &mut |part| {
                        has_node |= matches!(part, Part::Value(v) if matches!(v.kind, ValueKind::Node { .. }));
                        true
                    });
                });
                has_node
            }
            _ => false,
        })
    }

    /// When a limit of another field changes, that field is brought back between its limits.
    fn after_limits(&mut self, id: ClassId, written: &'p Class) {
        let mut limits: Vec<(ClassId, String)> = self.plan.limits.iter().filter(|(c, _)| self.world.is_built_on(id, *c)).cloned().collect();
        limits.sort();
        for (owner, name) in limits {
            let is_static = self.world.script(owner).and_then(|c| c.members.get(&name)).is_some_and(|m| m.is_static);
            if is_static && owner != id {
                continue;
            }
            let mut lines = Vec::new();
            for member in written.members.iter().filter(|m| m.modifiers.is_static == is_static) {
                let MemberKind::Field(Field { name: field, stays: Some(stays), .. }) = &member.kind else { continue };
                let mut uses = false;
                for limit in [&stays.low, &stays.high] {
                    walk::value(limit, &mut |part| {
                        uses |= matches!(part, Part::Value(v) if matches!(self.notes.uses.get(&v.id),
                            Some(Use::Member { member, .. }) if member.owner == Some(owner) && member.name == name));
                        true
                    });
                }
                if uses {
                    lines.push(format!("{0} = {0}", word(&field.text)));
                }
            }
            if owner != id && lines.is_empty() {
                continue;
            }
            self.quietly_at(written.name.span);
            self.push(format!("{}func __after_{name}() -> void:", if is_static { "static " } else { "" }));
            self.body_lines(|m| {
                if owner != id {
                    m.push(format!("super.__after_{name}()"));
                }
                lines.into_iter().for_each(|l| m.push(l));
            });
        }
    }

    fn tag(&mut self, tag: &Tag, field: &Field, ty: &Type) {
        let texts = |m: &mut Self, a: &Argument| m.value(&a.value).text;
        match tag.name.text.as_str() {
            "Group" => {
                let name = tag.arguments.first().map_or("\"\"".into(), |a| texts(self, a));
                self.push(format!("@export_group({name})"));
            }
            "Export" => {
                let named = |name: &str| tag.arguments.iter().find(|a| a.name.as_ref().is_some_and(|n| n.text == name)).cloned();
                let plain: Vec<&Argument> = tag.arguments.iter().filter(|a| a.name.is_none()).collect();
                if let Some(file) = named("file") {
                    let filter = texts(self, &file);
                    return self.push(format!("@export_file({filter})"));
                }
                if named("folder").is_some() {
                    return self.push("@export_dir");
                }
                if named("lines").is_some() {
                    return self.push("@export_multiline");
                }
                if let Some(Value { kind: ValueKind::Text(kind), .. }) = named("layers").map(|a| a.value) {
                    return self.push(format!("@export_flags_{kind}"));
                }
                if plain.len() >= 2 {
                    let mut parts: Vec<String> = plain.iter().map(|a| texts(self, a)).collect();
                    parts.extend(named("step").map(|s| texts(self, &s)));
                    return self.push(format!("@export_range({})", parts.join(", ")));
                }
                if let Some(limits) = field.stays.as_ref().and_then(|s| Some((flow::constant(&s.low)?, flow::constant(&s.high)?))) {
                    return self.push(match ty {
                        Type::Int => format!("@export_range({}, {})", limits.0 as i64, limits.1 as i64),
                        _ => format!("@export_range({:?}, {:?})", limits.0, limits.1),
                    });
                }
                self.push("@export");
            }
            _ => {}
        }
    }

    // Functions

    fn class_function(&mut self, id: ClassId, member: &Member, function: &'p Function) {
        let Some(Kind::Function(info)) = self.kind_of(member) else { return };
        let name = info.callback.clone().unwrap_or_else(|| function.name.text.clone());
        for tag in member.tags.iter().filter(|t| t.name.text == "Rpc") {
            let options: Vec<String> = tag.arguments.iter().map(|a| self.value(&a.value).text).collect();
            self.push(format!("@rpc({})", options.join(", ")));
        }
        let is_own = self.has_own_version(id, &function.name.text);
        let name = if is_own { format!("__own_{}", function.name.text) } else { word(&name) };
        self.function(&name, function, &info, member.modifiers.is_static);
    }

    /// Writes a function: its first line and its body.
    pub(super) fn function(&mut self, name: &str, function: &Function, info: &crate::check::world::Function, is_static: bool) {
        self.quietly_at(function.name.span);
        self.is_static = is_static;
        let (parameters, boxes) = self.parameters(function, info);
        let gives = self.type_ref(&info.gives);
        let start = if is_static { "static " } else { "" };
        let Some(body) = &function.body else {
            self.push("@abstract");
            return self.push(format!("func {name}({parameters}) -> {gives}"));
        };
        self.push(format!("{start}func {name}({parameters}) -> {gives}:"));
        self.function_body(&info.gives, boxes, waits::body(body), |m| m.body(body));
        self.is_static = false;
        self.default_functions(function, info, is_static);
    }

    /// A function for each default value that other scripts can't write themselves, like a constant of this class.
    fn default_functions(&mut self, function: &Function, info: &crate::check::world::Function, is_static: bool) {
        for (parameter, known) in function.parameters.iter().zip(info.parameters.iter()) {
            let (Some(default), Some(LeftOut::Made(_, name))) = (&parameter.default, &known.default) else { continue };
            self.quietly_at(parameter.name.span);
            let is_static = is_static || self.notes.constants.contains(&parameter.id);
            let gives = self.type_ref(&known.ty);
            self.push(format!("{}func {name}() -> {gives}:", if is_static { "static " } else { "" }));
            self.function_body(&known.ty, Vec::new(), false, |m| {
                let code = m.fitted(default);
                m.push(format!("return {}", code.text));
            });
        }
    }

    pub(super) fn function_body(&mut self, gives: &Type, boxes: Vec<String>, waits: bool, make: impl FnOnce(&mut Self)) {
        self.leave = if *gives == Type::Void { Leave::Nothing } else { Leave::Value(gives.clone()) };
        self.safe.clear();
        self.body_lines(|m| {
            m.quietly(|m| {
                boxes.into_iter().for_each(|b| m.push(b));
                m.watch(waits);
            });
            make(m);
            m.close();
        });
        self.leave = Leave::Nothing;
        self.watches_state = false;
    }

    /// The parameters as code, with the ones of Godot that were left out.
    fn parameters(&mut self, function: &Function, info: &crate::check::world::Function) -> (String, Vec<String>) {
        let mut written = Vec::new();
        let mut boxes = Vec::new();
        for (i, parameter) in function.parameters.iter().enumerate() {
            let (mut text, boxed) = self.parameter(parameter.id);
            if let Some(default) = &parameter.default {
                let made = info.parameters.get(i).and_then(|p| p.default.clone());
                text += &match made {
                    Some(LeftOut::Made(_, name)) => format!(" = {name}()"),
                    _ => format!(" = {}", self.fitted(default).text),
                };
            }
            written.push(text);
            boxes.extend(boxed);
        }
        written.extend(self.left_out(info));
        (written.join(", "), boxes)
    }

    /// The parameters Godot sends that the user's function doesn't name.
    pub(super) fn left_out(&mut self, info: &crate::check::world::Function) -> Vec<String> {
        let world = self.world;
        let Some(callback) = &info.callback else { return Vec::new() };
        let engine = world.parent_godot_class(self.class).and_then(|g| world.godot.member(g, callback));
        let Some((crate::godot::Member::Function(engine), _)) = engine else { return Vec::new() };
        let rest = engine.parameters.iter().enumerate().skip(info.parameters.len());
        rest.map(|(i, p)| format!("_{i}: {}", self.type_ref(&p.ty))).collect()
    }

    fn constructor(&mut self, id: ClassId, function: &'p Function, base: Option<&[Argument]>) {
        let world = self.world;
        let Some(own) = world.script(id).and_then(|c| c.constructor.clone()) else { return };
        let info = crate::check::world::Function { parameters: own, ..crate::check::world::Function::empty() };
        let (parameters, boxes) = self.parameters(function, &info);
        self.is_quiet = true;
        self.push(format!("func _init({parameters}) -> void:"));
        let above = world.parent(id).and_then(|p| world.line(p).find_map(|c| world.script(c).and_then(|c| c.constructor.clone())));
        let Some(body) = &function.body else { return };
        self.function_body(&Type::Void, boxes, false, |m| {
            m.is_quiet = base.is_none();
            if let Some(above) = above {
                let given = base.unwrap_or_default();
                let codes = m.in_order(&given.iter().map(|a| &a.value).collect::<Vec<_>>());
                let mut places = vec![None; above.len()];
                for (i, (argument, code)) in given.iter().zip(codes).enumerate() {
                    let place = argument.name.as_ref().map_or(Some(i), |n| above.iter().position(|p| *p.name == n.text));
                    if let Some(place) = place.and_then(|p| places.get_mut(p)) {
                        *place = Some(code.text);
                    }
                }
                let last = places.iter().rposition(|p| p.is_some()).map_or(0, |l| l + 1);
                let codes = places.into_iter().take(last).zip(above.iter());
                let codes: Vec<String> = codes.map(|(code, p)| code.unwrap_or_else(|| m.default_code(p))).collect();
                m.push(format!("super({})", codes.join(", ")));
            }
            m.body(body);
        });
        self.default_functions(function, &info, false);
    }

    // What happens just before `ready()`

    fn setup(&mut self, id: ClassId, written: &'p Class) {
        self.quietly_at(written.name.span);
        let class = self.world.class_name(id).to_string();
        let mut late = Vec::new();
        for member in &written.members {
            if let MemberKind::Field(Field { name, set: Some(set), .. }) = &member.kind
                && !member.modifiers.is_static
                && self.set_needs_ready(id, &set.body)
            {
                late.push(name.text.clone());
            }
        }
        let starts: Vec<&Member> =
            written.members.iter().filter(|m| matches!(m.kind, MemberKind::When(_) | MemberKind::Timed(_))).collect();
        if late.is_empty() && starts.is_empty() {
            return;
        }
        if !late.is_empty() {
            self.push(format!("var __ready_{class} := false"));
        }
        // The last one of the class, so every field is there.
        self.push(format!("@onready var __set_up_{class}: bool = __set_up_{class}_now()"));
        self.push(format!("func __set_up_{class}_now() -> bool:"));
        self.function_body(&Type::Bool, Vec::new(), false, |m| {
            if !late.is_empty() {
                m.push(format!("__ready_{class} = true"));
            }
            for name in &late {
                m.push(format!("if __late_{name}:"));
                m.deeper(|m| m.push(format!("{0} = {0}", word(name))));
            }
            starts.into_iter().for_each(|s| m.start(s));
            m.quietly(|m| m.push("return true"));
        });
    }

    /// A `when`, `after` or `every`, in the class or in a state.
    pub(super) fn start(&mut self, member: &'p Member) {
        // Getting it going is no step: what it does is one, when it happens.
        self.quietly_at(member.span);
        match &member.kind {
            MemberKind::When(when) => self.when(when),
            MemberKind::Timed(statement) => {
                let start = self.out.len();
                self.statement(statement);
                self.quiet_since(start);
            }
            _ => {}
        }
    }

    fn when(&mut self, when: &'p When) {
        let sent = self.notes.signals.get(&when.source.id).cloned().unwrap_or_default();
        let ids: Vec<Id> = when.names.iter().map(|n| n.0).collect();
        let waits = waits::body(&when.body);
        let mut work = self.function_text(&ids, Leave::Nothing, |m| {
            m.watch(waits);
            m.body(&when.body);
        });
        if sent.len() > ids.len() {
            work += &format!(".unbind({})", sent.len() - ids.len());
        }
        let connect = |m: &mut Self, signal: String| {
            let line = if m.in_state() { format!("__clock.listen({signal}, {work})") } else { format!("{signal}.connect({work})") };
            m.push(line);
        };
        let ValueKind::Member { target, name, safe } = &when.source.kind else {
            let signal = self.value(&when.source).text;
            return connect(self, signal);
        };
        if matches!(target.kind, ValueKind::This) || matches!(self.ty(target.id), Type::Name(_)) {
            let signal = self.value(&when.source).text;
            return connect(self, signal);
        }
        let mut code = match &target.kind {
            // Asked for in a way that doesn't complain: what is said below is clearer.
            ValueKind::Node { path, unique } => {
                unstable(format!("get_node_or_null({})", gdc::quoted(&format!("{}{path}", if *unique { "%" } else { "" }))))
            }
            _ => self.value(target),
        };
        if !code.is_stable {
            let place = self.name("t");
            self.push(format!("var {place}: Variant = {}", code.text));
            code = super::value::stable(place);
        }
        if !safe {
            let message = format!("there is no {} here, so this when does nothing", self.shown(target));
            self.push(format!("if {} == null:", code.text));
            let for_export = self.for_export;
            self.deeper(|m| {
                m.push_mistake(&message);
                if !for_export {
                    m.push("breakpoint");
                }
            });
        }
        self.push(format!("if {} != null:", code.text));
        self.deeper(|m| connect(m, format!("{}.{}", code.text, word(&name.text))));
    }
}
