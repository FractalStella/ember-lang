//! Checks files and classes: fields, functions, states, and what a class promised.

use super::fit::Fit;
use super::flow::{self, Flow};
use super::notes::{Local, Use};
use super::world::{self, MemberKind as Kind};
use super::{Checker, Function as Running, Limit};
use crate::ast::*;
use crate::godot::LeftOut;
use crate::source::{Span, closest};
use crate::types::{ClassId, Type};
use crate::walk::{self, Part};
use std::collections::{HashMap, HashSet};

/// Who can call it, whether it also runs here, and how it's sent.
const RPC_OPTIONS: &[&str] = &["any_peer", "authority", "call_local", "call_remote", "reliable", "unreliable", "unreliable_ordered"];

const TAGS: &[&str] = &["Export", "Group", "OnReady", "Tool", "Icon", "Rpc"];
const EVERY_FRAME: &[&str] = &["_process", "_physics_process"];

impl Checker<'_, '_> {
    pub(super) fn check_file(&mut self, file: usize) {
        self.file = file;
        let tree = &self.world.project.sources[file].parsed.file;
        for using in &tree.usings {
            self.check_using(using);
        }
        let classes: Vec<ClassId> = self.world.scripts().filter(|(_, c)| c.file == file).map(|(id, _)| id).collect();
        for class in classes {
            self.class = Some(class);
            self.check_class(class);
        }
        self.class = None;
        for small in &tree.small {
            if let Small::Enum(e) = small {
                self.enumeration(e);
            }
        }
    }

    fn check_using(&mut self, using: &Using) {
        if let Some(path) = &using.file {
            if !self.world.by_path.contains_key(&path.text) {
                self.error(path.span, format!("there is no script {}", path.text));
            }
            return;
        }
        let known = self.world.project.sources.iter().filter_map(|s| s.parsed.file.namespace.as_ref()).any(|n| n.text == using.name.text);
        if !known && !using.name.text.is_empty() {
            return self.error(using.name.span, format!("there is no namespace {}", using.name.text));
        }
        // Used when the file names a class of that namespace.
        let source = &self.world.project.sources[self.file];
        let of_it: HashSet<&str> = self
            .world
            .scripts()
            .filter(|(id, _)| self.world.namespace(*id) == Some(&using.name.text))
            .map(|(_, c)| c.name.as_str())
            .collect();
        let words = crate::lexer::lex_part(&source.text, Span::new(using.span.end as usize, source.text.len()));
        let used = words.tokens.iter().any(|t| matches!(&t.kind, crate::lexer::Kind::Word(w) if of_it.contains(w.as_str())));
        if !used {
            self.warn(using.span, "unused", format!("nothing here uses {}", using.name.text));
        }
    }

    fn check_class(&mut self, class: ClassId) {
        let written = self.world.written(class).expect("only Ember's classes are checked");
        self.tags(&written.tags);
        for member in &written.members {
            self.tags(&member.tags);
            match &member.kind {
                MemberKind::Field(field) => self.field(member, field, written.is_interface),
                MemberKind::Function(function) => self.class_function(member, function),
                MemberKind::Constructor { function, base } => self.constructor(class, function, base.as_deref()),
                MemberKind::Signal { name, .. } => self.hides_godot(name),
                MemberKind::Enum(e) => {
                    self.hides_godot(&e.name);
                    self.enumeration(e);
                }
                MemberKind::State(state) => self.check_state(class, state),
                MemberKind::When(when) => self.when(when),
                MemberKind::Timed(statement) => self.run(Running { name: "this".into(), ..Running::default() }, |c| c.statement(statement)),
            }
        }
        self.check_circles(written);
        self.promises(class, written);
    }

    fn tags(&mut self, tags: &[Tag]) {
        for tag in tags {
            if !TAGS.contains(&tag.name.text.as_str()) {
                let hint = closest(&tag.name.text, TAGS.iter().copied()).map(|t| format!(", did you mean {t}?")).unwrap_or_default();
                self.error(tag.name.span, format!("there is no tag \"{}\"{hint}", tag.name.text));
            }
            for argument in tag.arguments.iter().filter(|_| tag.name.text == "Rpc") {
                let is_known = match &argument.value.kind {
                    ValueKind::Text(option) => RPC_OPTIONS.contains(&option.as_str()),
                    ValueKind::Int(_) => true,
                    _ => false,
                };
                if !is_known {
                    self.error(argument.value.span, format!("Rpc takes {} or a channel number", RPC_OPTIONS.join(", ")));
                }
            }
        }
    }

    fn enumeration(&mut self, e: &Enum) {
        let mut names = HashSet::new();
        for (name, value) in &e.values {
            if !names.insert(&name.text) {
                self.error(name.span, format!("{} is already in {}", name.text, e.name.text));
            }
            if let Some(value) = value {
                self.run(Running::default(), |c| c.give(value, &Type::Int, &name.text));
            }
        }
        if e.values.is_empty() {
            self.error(e.name.span, format!("{} needs at least one value", e.name.text));
        }
    }

    /// Runs a check inside a fresh function.
    fn run<T>(&mut self, function: Running, check: impl FnOnce(&mut Self) -> T) -> T {
        self.function = function;
        self.flow = Flow::default();
        self.in_scope(check)
    }

    /// A member of the class with the name of one of Godot's.
    fn hides_godot(&mut self, name: &Name) {
        let Some(class) = self.class else { return };
        let Some(parent) = self.world.parent(class) else { return };
        if name.text == "state" && !self.world.state_names(class).is_empty() {
            return self.error(name.span, "state is taken: it says which state this is in");
        }
        if self.world.godot.class_ids.contains_key(name.text.as_str()) {
            return self.error(name.span, format!("{} is already a class in Godot", name.text));
        }
        let taken = self.world.member(parent, &name.text).filter(|m| !matches!(&m.kind, Kind::Function(f) if f.callback.is_some()));
        if let Some(owner) = taken.and_then(|m| m.owner) {
            self.error(name.span, format!("{} already has {}", self.world.class_name(owner), name.text));
        }
    }

    // Fields

    fn field(&mut self, member: &Member, field: &Field, in_interface: bool) {
        let name = &field.name;
        let m = &member.modifiers;
        if in_interface {
            return self.error(name.span, "an interface only lists functions");
        }
        for word in [(m.is_override, "override"), (m.is_abstract, "abstract")] {
            if word.0 {
                self.error(name.span, format!("only a function can be {}", word.1));
            }
        }
        if self.state.is_none() {
            self.hides_godot(name);
        }
        let place = self.place();
        // Its own problems were told when the class was read.
        let ty = self.world.resolve(&field.ty, place, &mut super::Problems::default());
        self.check_visible(&ty, field.ty.span);
        let has_tag = |tag: &str| member.tags.iter().any(|t| t.name.text == tag);
        let is_export = has_tag("Export");
        if is_export {
            self.export(member, field, &ty);
        }
        self.note().locals.insert(field.id, Local { name: name.text.clone(), ty: ty.clone(), is_shared: false });
        let is_computed = field.get.is_some() && field.set.is_none();
        let running =
            || Running { name: name.text.clone(), is_static: m.is_static || m.is_const, limit: Limit::Field, ..Running::default() };
        match &field.value {
            Some(value) => {
                if m.is_late {
                    self.error(name.span, format!("{} has a value, so it isn't late", name.text));
                }
                let needs_ready = self.run(running(), |c| {
                    c.give(value, &ty, &name.text);
                    c.needs_ready(value)
                });
                if let Some(needs_ready) = needs_ready {
                    let is_ready = has_tag("OnReady") || needs_ready.is_none();
                    if let (Some(why), false) = (needs_ready, is_ready) {
                        self.warn(value.span, "needs_ready", why);
                    }
                    if is_ready {
                        self.note().ready.insert(field.id);
                    }
                }
                if m.is_const && !self.is_constant(value) {
                    self.error(value.span, format!("{} is const: its value must be known before the game runs", name.text));
                }
            }
            None => {
                let is_filled = m.is_readonly && self.constructor_fills(&name.text);
                let needs_value = !self.has_start(&ty) && !m.is_late && !is_computed && !is_export && !is_filled;
                if needs_value {
                    let ty = self.world.type_name(&ty);
                    self.error(name.span, format!("{} has no value: give it one, or use late or {ty}?", name.text));
                } else if m.is_const {
                    self.error(name.span, format!("{} is const, so it needs a value", name.text));
                }
            }
        }
        if has_tag("OnReady") {
            self.note().ready.insert(field.id);
        }
        if let Some(stays) = &field.stays {
            let limits = self.run(running(), |c| c.stays(stays, &ty, &name.text));
            if let (Some(value), Some(limits)) = (&field.value, limits) {
                self.check_limits(&name.text, value, limits);
            }
        }
        if let Some(get) = &field.get {
            let function = Running { gives: Some(ty.clone()), limit: Limit::Getter, ..running() };
            self.function_body(function, &[], get, name.span);
        }
        if let Some(set) = &field.set {
            let function = Running { limit: Limit::Setter, changed: changed_in(&set.body), ..running() };
            self.run(function, |c| {
                let value = Name { text: "value".into(), span: name.span };
                c.declare(&value, set.id, ty.clone());
                if let Some(value) = c.variable("value") {
                    value.may_be_unused = true;
                }
                c.body(&set.body);
            });
        }
    }

    fn constructor_fills(&self, field: &str) -> bool {
        let members = self.class.map(|c| self.world.written_members(c, None)).unwrap_or_default();
        members.iter().any(|m| match &m.kind {
            MemberKind::Constructor { function: Function { body: Some(body), .. }, .. } => changed_in(body).contains(field),
            _ => false,
        })
    }

    /// Whether a field of this type has something in it from the start: 0, "", an empty list...
    fn has_start(&self, ty: &Type) -> bool {
        !matches!(ty, Type::Class(_) | Type::Function(_))
    }

    fn export(&mut self, member: &Member, field: &Field, ty: &Type) {
        let name = &field.name;
        if member.modifiers.is_static || member.modifiers.is_const || self.state.is_some() {
            self.error(name.span, format!("{} can't be in the inspector", name.text));
        }
        fn can_show(c: &Checker, ty: &Type) -> bool {
            match ty.solid() {
                Type::Class(class) => c.world.is_godot_kind(class, "Node") || c.world.is_godot_kind(class, "Resource"),
                Type::List(item) => can_show(c, &item),
                Type::Dictionary(pair) => can_show(c, &pair.0) && can_show(c, &pair.1),
                Type::Function(_) | Type::Signal(_) | Type::Value("Callable" | "Signal" | "RID") => false,
                _ => true,
            }
        }
        if !can_show(self, ty) {
            self.error(name.span, format!("the inspector can't show {}", self.world.a(ty)));
        }
    }

    /// Whether a value can only be known just before `ready()`. `Some(None)` when Ember arranges that by itself, because of
    /// a `$` in it, and `Some(Some(why))` when the field must say `[OnReady]`.
    fn needs_ready(&mut self, value: &Value) -> Option<Option<String>> {
        let class = self.class?;
        if self.function.is_static {
            return None;
        }
        let mut names = Vec::new();
        let mut has_node = false;
        walk::value(value, &mut |part| {
            if let Part::Value(v) = part {
                has_node |= matches!(v.kind, ValueKind::Node { .. });
                if let ValueKind::Name(name) = &v.kind {
                    names.push((v.id, name.clone()));
                }
            }
            !walk::runs_later(part)
        });
        if has_node {
            return Some(None);
        }
        for (id, name) in names {
            let Some(Use::Member { member, .. }) = self.note().uses.get(&id).cloned() else { continue };
            let own_field = self.world.written_members(class, None).into_iter().find_map(|m| match &m.kind {
                MemberKind::Field(f) if f.name.text == name => Some(f.id),
                _ => None,
            });
            if own_field.is_some_and(|f| self.note().ready.contains(&f)) {
                return Some(None);
            }
            let is_node = self.is_node();
            let why = match &member.kind {
                Kind::Field(f) if f.is_export => Some(format!("{name} isn't filled in yet: add [OnReady]")),
                Kind::Field(f) if f.is_godot && is_node => Some(format!("{name} isn't known yet: add [OnReady]")),
                Kind::Function(_) if is_node && self.world.script(member.owner?).is_none() && !member.is_static => {
                    Some(format!("{name}() doesn't work yet: add [OnReady]"))
                }
                _ => None,
            };
            if why.is_some() {
                return Some(why);
            }
        }
        None
    }

    fn is_constant(&mut self, value: &Value) -> bool {
        let mut good = true;
        walk::value(value, &mut |part| {
            if let Part::Value(v) = part {
                good &= match &v.kind {
                    ValueKind::Name(_) | ValueKind::Member { .. } => match self.notes[self.file].uses.get(&v.id) {
                        Some(Use::Member { member, .. }) => matches!(member.kind, Kind::Constant(_) | Kind::Enum(_)),
                        Some(Use::Local(_) | Use::Autoload(_) | Use::Singleton(_) | Use::CurrentState) => false,
                        Some(Use::Special(name)) => *name == "preload",
                        _ => true,
                    },
                    ValueKind::New { .. } | ValueKind::Lambda { .. } | ValueKind::Node { .. } | ValueKind::This | ValueKind::Await(_) => {
                        false
                    }
                    // Godot works these out by itself: `Vector2(1, 2)`, `sin(0.5)`. Not what a value can do, like `NAMES.size()`.
                    ValueKind::Call { function, .. } => matches!(function.kind, ValueKind::Name(_)),
                    ValueKind::Filled(_) | ValueKind::Switch { .. } | ValueKind::Fallback { .. } | ValueKind::As { .. } => false,
                    _ => true,
                };
            }
            good
        });
        good
    }

    /// `int a = b;` and `int b = a;`: neither can come first.
    fn check_circles(&mut self, written: &Class) {
        let mut needs: HashMap<&str, Vec<String>> = HashMap::new();
        for member in &written.members {
            let MemberKind::Field(Field { name, value: Some(value), .. }) = &member.kind else { continue };
            let mut used = Vec::new();
            walk::value(value, &mut |part| {
                if let Part::Value(v) = part
                    && let Some(Use::Member { .. }) = self.notes[self.file].uses.get(&v.id)
                {
                    used.extend(flow::written(v));
                }
                !walk::runs_later(part)
            });
            needs.insert(&name.text, used);
        }
        for member in &written.members {
            let MemberKind::Field(Field { name, .. }) = &member.kind else { continue };
            let (mut seen, mut next) = (HashSet::new(), vec![name.text.as_str()]);
            while let Some(field) = next.pop() {
                let used = needs.get(field).map_or(&[][..], |n| n);
                if used.contains(&name.text) {
                    self.error(name.span, format!("{} needs itself for its own value", name.text));
                    break;
                }
                next.extend(used.iter().map(|u| u.as_str()).filter(|u| seen.insert(*u)));
            }
        }
    }

    // Functions

    /// Checks a function with its parameters, and that it gives a value on every path.
    fn function_body(&mut self, function: Running, parameters: &[(Id, Name, Type)], body: &Body, span: Span) {
        let gives = function.gives.clone();
        let name = function.name.clone();
        self.run(function, |c| {
            for (id, name, ty) in parameters {
                c.declare(name, *id, ty.clone());
                if c.function.parameters_are_given
                    && let Some(parameter) = c.variable(&name.text)
                {
                    parameter.may_be_unused = true;
                }
            }
            match (body, &gives) {
                (Body::Line(line), Some(gives)) if matches!(line.kind, StatementKind::Value(_)) => {
                    let StatementKind::Value(value) = &line.kind else { return };
                    c.give(value, gives, "");
                }
                _ => {
                    c.body(body);
                    if let (Some(gives), false) = (&gives, c.flow.ended) {
                        c.error(span, format!("{name} must give {} on every path", c.world.a(gives)));
                    }
                }
            }
        });
    }

    fn class_function(&mut self, member: &Member, function: &Function) {
        let Some(class) = self.class else { return };
        let name = &function.name;
        let state = self.state.clone();
        let info = self.world.script(class).and_then(|c| match &state {
            Some(state) => c.states.iter().find(|s| s.name == *state)?.members.get(&name.text),
            None => c.members.get(&name.text),
        });
        let Some(Kind::Function(info)) = info.map(|m| m.kind.clone()) else { return };
        let m = &member.modifiers;
        for word in [(m.is_const, "const"), (m.is_readonly, "readonly"), (m.is_late, "late")] {
            if word.0 {
                self.error(name.span, format!("a function can't be {}", word.1));
            }
        }
        self.check_function_name(class, name, &info, m, state.is_some());
        let types: Vec<(Id, Name, Type)> =
            function.parameters.iter().zip(info.parameters.iter()).map(|(p, i)| (p.id, p.name.clone(), i.ty.clone())).collect();
        self.default_values(&function.parameters, &types, &info.parameters);
        for (parameter, (_, _, ty)) in function.parameters.iter().zip(&types) {
            self.check_visible(ty, parameter.ty.span);
        }
        if let Some(ty) = &function.ty {
            self.check_visible(&info.gives, ty.span);
        }
        let Some(body) = &function.body else {
            let is_interface = self.world.script(class).is_some_and(|c| c.is_interface);
            if !is_interface && !self.world.script(class).is_some_and(|c| c.is_abstract) {
                self.error(name.span, format!("{} isn't abstract, so {} needs a body", self.world.class_name(class), name.text));
            }
            for (id, name, ty) in types {
                self.note().locals.insert(id, Local { name: name.text, ty, is_shared: false });
            }
            return;
        };
        let running = Running {
            name: name.text.clone(),
            gives: Some(info.gives.clone()).filter(|g| *g != Type::Void),
            is_static: m.is_static,
            is_every_frame: info.callback.as_deref().is_some_and(|c| EVERY_FRAME.contains(&c)),
            parameters_are_given: m.is_override || self.world.is_from_interface(class, &name.text),
            limit: if state.is_some() && name.text == "exit" { Limit::Exit } else { Limit::None },
            changed: changed_in(body),
            ..Running::default()
        };
        self.function_body(running, &types, body, name.span);
    }

    fn default_values(&mut self, parameters: &[Parameter], types: &[(Id, Name, Type)], known: &[crate::godot::Parameter]) {
        let mut optional = false;
        for ((parameter, (_, name, ty)), known) in parameters.iter().zip(types).zip(known) {
            if let Some(default) = &parameter.default {
                optional = true;
                self.run(Running { limit: Limit::Field, ..Running::default() }, |c| c.give(default, ty, &name.text));
                if self.is_constant(default) {
                    self.note().constants.insert(parameter.id);
                } else if let Some(LeftOut::Made(class, made)) = &known.default {
                    self.changing_defaults.insert((*class, made.clone()));
                }
            } else if optional {
                self.error(name.span, format!("{} needs a default value too, because one before it has one", name.text));
            }
        }
    }

    fn check_function_name(&mut self, class: ClassId, name: &Name, info: &world::Function, m: &Modifiers, in_state: bool) {
        let world = self.world;
        let is_node = self.is_node();
        let parent = world.parent(class);
        let godot = world.parent_godot_class(class);
        if in_state && matches!(name.text.as_str(), "enter" | "exit") && (info.gives != Type::Void || !info.parameters.is_empty()) {
            self.error(name.span, format!("{0} looks like this: void {0}()", name.text));
        }
        if name.text == "ready" && in_state {
            return self.error(name.span, "ready can't be in a state: use enter");
        }
        if m.is_static && info.callback.is_some() {
            return self.error(name.span, format!("{} can't be static: Godot calls it for each object", name.text));
        }
        if let (Some(callback), Some(godot)) = (&info.callback, godot) {
            self.check_callback(godot, name, info, callback);
        } else if let Some(plain) = name.text.strip_prefix('_').filter(|n| godot.is_some_and(|g| world.godot.callback(g, n).is_some())) {
            return self.error(name.span, format!("{plain} has no underscore in Ember"));
        }
        let before = if in_state {
            let state = self.state.clone().unwrap_or_default();
            let found = world.state(class, &state).into_iter().filter(|(c, _)| *c != class).find_map(|(_, s)| s.members.get(&name.text));
            found.cloned()
        } else {
            parent
                .and_then(|p| world.member(p, &name.text))
                .filter(|b| world.script(b.owner.unwrap_or(class)).is_some_and(|c| !c.is_interface) || info.callback.is_none())
        };
        let from_interface = before.as_ref().and_then(|b| b.owner).and_then(|o| world.script(o)).is_some_and(|c| c.is_interface);
        match before.filter(|_| !from_interface) {
            Some(world::Member { kind: Kind::Function(base), owner, access, .. }) => {
                let owner_name = owner.map_or("", |o| world.class_name(o));
                if base.only_in_states {
                } else if in_state {
                    // `override state` said it already.
                    self.same_shape(name, info, &base, owner_name);
                } else if owner.is_none_or(|o| world.script(o).is_none()) {
                    self.error(name.span, format!("{owner_name} already has {}", name.text));
                } else if access == Access::Private && !m.is_override {
                    self.error(name.span, format!("{owner_name} has a private {}: pick another name", name.text));
                } else if !m.is_override {
                    self.error(name.span, format!("{owner_name} already has {}: write override", name.text));
                } else {
                    self.same_shape(name, info, &base, owner_name);
                    if name.text == "ready" && !self.calls_base(class, "ready") {
                        self.warn(name.span, "no_base_call", format!("this skips ready() of {owner_name}: call base.ready()"));
                    }
                }
            }
            Some(member) => {
                // `void ready()` is the function, `enemy.ready` the signal.
                if info.callback.is_none() {
                    let owner = member.owner.map_or("", |o| world.class_name(o));
                    self.error(name.span, format!("{owner} already has {}", name.text));
                }
            }
            None if m.is_override => {
                let parent = parent.map_or("the parent class", |p| world.class_name(p));
                self.error(name.span, format!("{parent} has no {} to override", name.text));
            }
            None if is_node && info.callback.is_none() => self.near_callback(name, info, godot),
            None => {}
        }
    }

    fn calls_base(&self, class: ClassId, function: &str) -> bool {
        self.world.written_members(class, None).into_iter().any(|m| {
            let MemberKind::Function(Function { name, body: Some(body), .. }) = &m.kind else { return false };
            let mut found = false;
            walk::body(body, &mut |part| {
                found |= matches!(part, Part::Value(Value { kind: ValueKind::Member { target, name, .. }, .. })
                    if matches!(target.kind, ValueKind::Base) && name.text == function);
                true
            });
            name.text == function && found
        })
    }

    fn check_callback(&mut self, godot: ClassId, name: &Name, info: &world::Function, callback: &str) {
        let Some((crate::godot::Member::Function(engine), _)) = self.world.godot.member(godot, callback) else { return };
        let gives = engine.gives.clone().unwrap_or(Type::Void);
        if self.fit(&info.gives, &gives) != Fit::Yes || (gives == Type::Void) != (info.gives == Type::Void) {
            self.error(name.span, format!("{} must give {}", name.text, self.world.a(&gives)));
        }
        let shown: Vec<String> = engine.parameters.iter().map(|p| format!("{} {}", self.world.type_name(&p.ty), p.name)).collect();
        let fits = info.parameters.len() <= engine.parameters.len()
            && info.parameters.iter().zip(engine.parameters.iter()).all(|(own, sent)| self.fit(&sent.ty, &own.ty) == Fit::Yes);
        if !fits {
            self.error(name.span, format!("Godot calls it like this: {}({})", name.text, shown.join(", ")));
        }
    }

    fn same_shape(&mut self, name: &Name, info: &world::Function, base: &world::Function, owner: &str) {
        let same = info.parameters.len() >= base.parameters.len() || info.callback.is_some();
        let same = same
            && info.parameters.iter().zip(base.parameters.iter()).all(|(a, b)| a.ty == b.ty || a.ty.is_unknown() || b.ty == Type::Variant);
        let extra = info.parameters.iter().skip(base.parameters.len()).all(|p| p.optional || info.callback.is_some());
        let gives = info.gives == base.gives
            || base.gives == Type::Variant
            || self.fit(&info.gives, &base.gives) == Fit::Yes && info.gives.class().is_some();
        if !(same && extra && gives) {
            let shown: Vec<String> = base.parameters.iter().map(|p| format!("{} {}", self.world.type_name(&p.ty), p.name)).collect();
            let gives = if base.gives == Type::Void { "void".to_string() } else { self.world.type_name(&base.gives) };
            self.error(name.span, format!("in {owner} it is {gives} {}({})", name.text, shown.join(", ")));
        } else if info.waits && !base.waits && base.gives != Type::Void {
            self.error(name.span, format!("{} can't wait: in {owner} it doesn't", name.text));
        }
    }

    /// `phisics_process`: would never run.
    fn near_callback(&mut self, name: &Name, info: &world::Function, godot: Option<ClassId>) {
        let Some(godot) = godot else { return };
        let mut names = Vec::new();
        for class in self.world.godot.lines(godot) {
            let members = self.world.godot.members(class).iter();
            // One that takes or gives something else is clearly meant as the user's own.
            let alike = |f: &crate::godot::Function| {
                let gives = f.gives.as_ref().unwrap_or(&Type::Void);
                f.is_callback && info.parameters.len() <= f.parameters.len() && info.gives == *gives
            };
            names.extend(members.filter(|(_, m)| matches!(m, crate::godot::Member::Function(f) if alike(f))).map(|(n, _)| &n[1..]));
        }
        const SHORTEST: usize = 5;
        if let Some(near) = closest(&name.text, names.into_iter().filter(|n| n.len() >= SHORTEST)) {
            self.warn(name.span, "near_callback", format!("{} is close to {near}, and Godot won't call it", name.text));
        }
    }

    fn constructor(&mut self, class: ClassId, function: &Function, base: Option<&[Argument]>) {
        let Some(info) = self.world.script(class).and_then(|c| c.constructor.clone()) else { return };
        let types: Vec<(Id, Name, Type)> =
            function.parameters.iter().zip(info.iter()).map(|(p, i)| (p.id, p.name.clone(), i.ty.clone())).collect();
        self.default_values(&function.parameters, &types, &info);
        let Some(body) = &function.body else { return };
        let parent = self.world.parent(class);
        let wanted = parent.and_then(|p| self.world.line(p).find_map(|c| self.world.script(c).and_then(|c| c.constructor.clone())));
        let parent_name = parent.map_or("", |p| self.world.class_name(p)).to_string();
        if base.is_none() && wanted.as_ref().is_some_and(|w| w.iter().any(|p| !p.optional)) {
            self.error(function.name.span, format!("{parent_name} needs values: add : base(...)"));
        }
        let running =
            Running { name: function.name.text.clone(), limit: Limit::Constructor, changed: changed_in(body), ..Running::default() };
        self.run(running, |c| {
            for (id, name, ty) in &types {
                c.declare(name, *id, ty.clone());
            }
            if let Some(arguments) = base {
                // Only its values are looked at: the call itself has no value to hang notes on.
                let call =
                    Value { id: function.parameters.first().map_or(0, |p| p.id), kind: ValueKind::Missing, span: function.name.span };
                let kept = c.note().arguments.remove(&call.id);
                c.arguments(&call, &parent_name, &wanted.unwrap_or_else(|| [].into()), false, arguments);
                c.note().arguments.remove(&call.id);
                if let Some(kept) = kept {
                    c.note().arguments.insert(call.id, kept);
                }
            }
            c.body(body);
        });
    }

    // States and `when`

    fn check_state(&mut self, class: ClassId, state: &State) {
        self.need_node(state.name.span, "state");
        let name = &state.name.text;
        let above = self.world.state(class, name).into_iter().find(|(c, _)| *c != class).map(|(c, _)| c);
        match above {
            Some(owner) if !state.is_override => {
                self.error(state.name.span, format!("{} already has state {name}: write override", self.world.class_name(owner)));
            }
            None if state.is_override => self.error(state.name.span, format!("there is no state {name} to override")),
            None if self.world.member(class, name).is_some() => self.error(state.name.span, format!("{name} already exists here")),
            None if self.world.class_named(name, self.file).is_some() => {
                self.error(state.name.span, format!("{name} is already a class: pick another name"));
            }
            _ => {}
        }
        self.state = Some(name.clone());
        for member in &state.members {
            self.tags(&member.tags);
            match &member.kind {
                MemberKind::Field(field) => self.field(member, field, false),
                MemberKind::Function(function) => {
                    self.class_function(member, function);
                    self.same_as_class(class, function);
                }
                MemberKind::When(when) => self.when(when),
                MemberKind::Timed(statement) => self.run(Running { name: "this".into(), ..Running::default() }, |c| c.statement(statement)),
                MemberKind::Constructor { function, .. } => self.error(function.name.span, "code goes inside a function"),
                MemberKind::Signal { name, .. } => self.error(name.span, "a signal goes in the class, not in a state"),
                MemberKind::Enum(e) => self.error(e.name.span, "an enum goes in the class, not in a state"),
                MemberKind::State(_) => {}
            }
        }
        self.state = None;
    }

    /// A state's version of a function must look like the class's one, and one that gives a value must always be there.
    fn same_as_class(&mut self, class: ClassId, function: &Function) {
        let name = &function.name;
        let Some(state) = self.state.clone() else { return };
        let own = self.world.state(class, &state).into_iter().find_map(|(_, s)| s.members.get(&name.text)).cloned();
        let (Some(world::Member { kind: Kind::Function(own), .. }), Some(world::Member { kind: Kind::Function(shared), owner, .. })) =
            (own, self.world.member(class, &name.text))
        else {
            return;
        };
        if own.callback.is_some() || matches!(name.text.as_str(), "enter" | "exit") {
            return;
        }
        let owner = owner.map_or("", |o| self.world.class_name(o)).to_string();
        if shared.only_in_states {
            let missing = self
                .world
                .state_names(class)
                .into_iter()
                .find(|s| !self.world.state(class, s).iter().any(|(_, s)| s.members.contains_key(&name.text)));
            if let (Some(missing), true) = (missing, own.gives != Type::Void) {
                self.error(name.span, format!("{} gives a value, so {missing} or {owner} needs it too", name.text));
            }
        }
        self.same_shape(name, &own, &shared, &owner);
    }

    fn when(&mut self, when: &When) {
        self.need_node(when.source.span, "when");
        let running = Running { name: "when".into(), changed: changed_in(&when.body), ..Running::default() };
        self.run(running, |c| {
            let sent = c.when_source(&when.source);
            if let Some(extra) = sent.as_ref().and_then(|s| when.names.get(s.len())) {
                let signal = when.source.span.text(&c.world.project.sources[c.file].text).rsplit('.').next().unwrap_or("").to_string();
                let sends = match sent.as_ref().map_or(0, |s| s.len()) {
                    0 => "nothing".to_string(),
                    1 => "one value".to_string(),
                    n => format!("{n} values"),
                };
                c.error(extra.1.span, format!("{signal} sends {sends}"));
            }
            if let Some(sent) = &sent {
                c.note().signals.insert(when.source.id, sent.clone());
            }
            for (i, (id, name)) in when.names.iter().enumerate() {
                let ty = sent.as_ref().and_then(|s| s.get(i)).cloned().unwrap_or(Type::Unknown);
                c.declare(name, *id, ty);
                if let Some(variable) = c.variable(&name.text) {
                    // Left out from the last one on: earlier ones have to stay.
                    variable.may_be_unused = i + 1 < when.names.len();
                }
            }
            c.body(&when.body);
        });
    }

    /// The values the signal of a `when` sends.
    fn when_source(&mut self, source: &Value) -> Option<Vec<Type>> {
        let class = self.class?;
        let (holder, name) = match &source.kind {
            ValueKind::Name(name) => (class, Name { text: name.clone(), span: source.span }),
            ValueKind::Member { target, name, safe } => {
                let ty = match &target.kind {
                    ValueKind::Node { path, unique } => {
                        let ty = self.node(target.span, path, *unique, None, *safe);
                        self.note().types[target.id as usize] = ty.clone();
                        ty
                    }
                    _ => self.value(target, None),
                };
                if ty.is_nullable() && !safe {
                    self.error(target.span, format!("{} can be null: write ?.{}", self.short_text(target), name.text));
                }
                let ty = if let Type::Name(inner) = &ty { (**inner).clone() } else { ty };
                match ty.solid() {
                    Type::Class(holder) => (holder, name.clone()),
                    Type::Unknown => return None,
                    other => {
                        self.error(target.span, format!("{} is {}, it has no signals", self.short_text(target), self.world.a(&other)));
                        return None;
                    }
                }
            }
            ValueKind::Missing => return None,
            _ => {
                self.error(source.span, format!("which signal? write when {}.pressed", self.short_text(source)));
                return None;
            }
        };
        if name.text.is_empty() {
            return None;
        }
        match self.world.member(holder, &name.text) {
            Some(member @ world::Member { kind: Kind::Signal(_), .. }) => {
                self.check_access(&member, name.span);
                self.used.insert((member.owner.unwrap_or(holder), name.text.clone()));
                match self.use_member(source, member, None) {
                    Type::Signal(sent) => Some(sent.to_vec()),
                    _ => None,
                }
            }
            _ if self.world.is_open(holder) => None,
            _ => {
                let owner = match &source.kind {
                    ValueKind::Member { target, .. } => match &target.kind {
                        ValueKind::Node { path, .. } => path.rsplit('/').next().unwrap_or(path),
                        _ => self.world.class_name(holder),
                    },
                    _ => self.world.class_name(holder),
                };
                self.error(name.span, format!("{owner} has no signal \"{}\"", name.text));
                None
            }
        }
    }

    // Promises

    fn promises(&mut self, class: ClassId, written: &Class) {
        if written.is_interface || written.is_abstract {
            return;
        }
        let world = self.world;
        for owner in world.line(class) {
            let Some(script) = world.script(owner) else { break };
            let mut interfaces: Vec<ClassId> = script.interfaces.clone();
            while let Some(interface) = interfaces.pop() {
                let Some(promise) = world.script(interface) else { continue };
                interfaces.extend(&promise.interfaces);
                let mut names: Vec<&world::Member> = promise.members.values().collect();
                names.sort_by_key(|m| m.span.start);
                for member in names {
                    self.keeps(class, member, interface, &written.name);
                }
            }
            for member in script.members.values().filter(|m| matches!(&m.kind, Kind::Function(f) if f.is_abstract)) {
                self.keeps(class, member, owner, &written.name);
            }
        }
    }

    fn keeps(&mut self, class: ClassId, promised: &world::Member, from: ClassId, name: &Name) {
        let world = self.world;
        let own = world.line(class).filter_map(|c| world.script(c)).find_map(|c| c.members.get(&promised.name));
        let is_real = |m: &&world::Member| !matches!(&m.kind, Kind::Function(f) if f.is_abstract);
        let (Some(own), Kind::Function(wanted)) = (own.filter(is_real), &promised.kind) else {
            return self.error(name.span, format!("{} must have {}, from {}", name.text, promised.name, world.class_name(from)));
        };
        self.used.insert((own.owner.unwrap_or(class), own.name.clone()));
        if let Kind::Function(found) = &own.kind {
            let place = if own.owner == Some(class) { own.span } else { name.span };
            self.same_shape(&Name { text: own.name.clone(), span: place }, found, wanted, world.class_name(from));
        }
    }

    // After all files

    pub(super) fn check_unused(&mut self) {
        let world = self.world;
        for (id, class) in world.scripts().filter(|(_, c)| c.language == world::Language::Ember) {
            self.file = class.file;
            let used = |c: &Self, name: &str| c.used.contains(&(id, name.to_string()));
            for member in class.members.values() {
                let what = match &member.kind {
                    Kind::Signal(_) if member.access != Access::Public || !self.is_named_elsewhere(&member.name) => "",
                    Kind::Field(_) | Kind::Function(_) if member.access == Access::Private => "",
                    _ => continue,
                };
                let is_callback = matches!(&member.kind, Kind::Function(f) if f.callback.is_some());
                if !used(self, &member.name) && !is_callback {
                    self.warn(member.span, "unused", format!("nobody uses {}{what}", member.name));
                }
            }
            for member in class.members.values() {
                let is_late = matches!(&member.kind, Kind::Field(f) if f.is_late && !f.is_export);
                if is_late && !self.filled.contains(&(id, member.name.clone())) {
                    self.warn(member.span, "never_filled", format!("nothing ever fills {}", member.name));
                }
            }
            let goes = |c: &Self| c.goes.iter().any(|g| world.is_built_on(*g, id) || world.is_built_on(id, *g));
            if let (Some(first), false) = (class.states.first(), goes(self)) {
                let span = world.written(id).into_iter().flat_map(|w| &w.members).find_map(|m| match &m.kind {
                    MemberKind::State(s) if s.name.text == first.name => Some(s.name.span),
                    _ => None,
                });
                self.warn(span.unwrap_or_default(), "no_first_state", "nothing ever goes to a state: write go in ready()");
            }
        }
    }

    /// Whether a scene or GDScript file mentions a name, for signals connected there.
    fn is_named_elsewhere(&self, name: &str) -> bool {
        let project = self.world.project;
        !project.scripts.is_empty() || project.scenes.values().any(|s| s.connected.iter().any(|c| c == name))
    }
}

/// What a body gives a new value.
fn changed_in(body: &Body) -> HashSet<String> {
    flow::changed_in(|visit| walk::body(body, visit))
}
