//! Tooltips: what something is, in Ember's own words, with the `///` text written above it.

use super::View;
use super::help;
use super::names::{Named, Thing};
use crate::ast;
use crate::check::world::{Function, Language, Member, MemberKind, World};
use crate::godot::{self, LeftOut, Parameter};
use crate::lexer::{self, Kind};
use crate::source::Span;
use crate::types::{ClassId, Type};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tooltip {
    pub span: Span,
    /// `late Player shooter`
    pub code: String,
    pub text: String,
}

pub use help::tooltip as help;

impl View<'_, '_> {
    pub fn tooltip(&self, path: &str, at: u32) -> Option<Tooltip> {
        if let Some(named) = self.named_at(path, at) {
            let (code, text) = self.describe(named, self.file(path))?;
            return Some(Tooltip { span: named.span, code, text });
        }
        let source = self.source(self.file(path)?);
        let token = lexer::lex(&source.text).tokens.into_iter().find(|t| t.span.start <= at && at < t.span.end)?;
        let written = token.span.text(&source.text).to_string();
        let (code, text) = match token.kind {
            Kind::Word(word) => {
                let (usage, text) = help::tooltip(&word)?;
                (usage.to_string(), text)
            }
            Kind::Degrees(value) => (written, format!("{} radians", short(value.to_radians()))),
            Kind::Seconds(value) => (written, if value == 1.0 { "1 second".into() } else { format!("{} seconds", short(value)) }),
            _ => return None,
        };
        Some(Tooltip { span: token.span, code, text })
    }

    /// What a name is: its code and its text.
    fn describe(&self, named: &Named, file: Option<usize>) -> Option<(String, String)> {
        let world = self.world();
        let notes = file.map(|f| &self.checked.notes[f]);
        let value_type = named.id.and_then(|id| notes.map(|n| n.ty(id).clone()));
        let nothing = String::new;
        Some(match &named.thing {
            Thing::Local(file, id) => {
                let local = self.checked.notes[*file].locals.get(id)?;
                let known = value_type.filter(|t| !named.is_definition && *t != local.ty && !t.is_unknown());
                let text = known.map(|t| format!("Checked above: here it is {}.", world.a(&t))).unwrap_or_default();
                (format!("{} {}", world.type_name(&local.ty), local.name), text)
            }
            Thing::Member { owner, state, name } => {
                let member = self.member(*owner, state.as_deref(), name)?;
                let mut text = self.doc(&named.thing);
                if let (MemberKind::Field(field), Some(known)) = (&member.kind, value_type)
                    && notes.is_some_and(|n| named.id.is_some_and(|id| n.narrowed.contains_key(&id)))
                    && known != field.ty
                {
                    add_line(&mut text, &format!("Checked above: here it is {}.", world.a(&known)));
                }
                (self.member_code(&member), text)
            }
            // A state that doesn't exist only has an error.
            Thing::State { owner, name } if world.state(*owner, name).is_empty() => return None,
            Thing::State { name, .. } => {
                let (_, help) = help::tooltip("state")?;
                let doc = self.doc(&named.thing);
                (format!("state {name}"), if doc.is_empty() { help } else { doc })
            }
            Thing::Class(class) => (self.class_code(*class), self.doc(&named.thing)),
            Thing::Enum(id) => {
                const MOST: usize = 12;
                let e = world.enumeration(*id);
                let shown: Vec<&str> = e.values.iter().take(MOST).map(|v| v.as_str()).collect();
                let more = if e.values.len() > MOST { ", ..." } else { "" };
                (format!("enum {} {{ {}{more} }}", e.name, shown.join(", ")), self.doc(&named.thing))
            }
            Thing::EnumValue(id, name) => (format!("{}.{name}", world.type_name(&Type::Enum(*id))), nothing()),
            Thing::Namespace(name) => (format!("namespace {name}"), nothing()),
            Thing::ValueType(name) => (name.clone(), value_type_text(name).to_string()),
            Thing::ValueMember { of, name } => {
                let member = world.godot.values.get(of.as_str()).and_then(|v| v.members.get(name.as_str()));
                match member {
                    Some(member) => (self.godot_code(name, member), nothing()),
                    None => (format!("{of}.{name}()"), nothing()),
                }
            }
            Thing::Global(name) => (self.godot_code(name, world.godot.globals.get(name.as_str())?), nothing()),
            Thing::Autoload(name) => {
                let ty = world.autoloads.get(name).filter(|t| !t.is_unknown());
                (
                    ty.map_or(name.clone(), |t| format!("{} {name}", world.type_name(t))),
                    "An autoload: always there, for every script.".into(),
                )
            }
            Thing::Singleton(name) => (name.clone(), "Part of Godot: always there, for every script.".into()),
            Thing::Ember(word) => match help::tooltip(word) {
                Some((usage, text)) => (usage.to_string(), text),
                None => (format!("with {word}"), help::tooltip("with")?.1),
            },
            Thing::Node { scene, path } => {
                let class = world.node_class(scene, path)?;
                let name = if path.is_empty() { "the root" } else { path };
                (format!("{} {name}", world.class_name(class)), format!("A node in {}.", scene.trim_start_matches("res://")))
            }
            Thing::File(path) => (path.clone(), nothing()),
            Thing::Input(name) => (format!("\"{name}\""), "An input action.".into()),
            Thing::Group(name) => (format!("\"{name}\""), "A group of nodes.".into()),
        })
    }

    /// A member of a class, or of one of its states.
    pub fn member(&self, owner: ClassId, state: Option<&str>, name: &str) -> Option<Member> {
        let world = self.world();
        match state {
            Some(state) => world.state(owner, state).into_iter().find_map(|(_, s)| s.members.get(name)).cloned(),
            None => world.member(owner, name),
        }
    }

    pub fn member_code(&self, member: &Member) -> String {
        let world = self.world();
        let name = &member.name;
        match &member.kind {
            MemberKind::Field(field) => {
                let words = [(member.is_static, "static "), (field.is_readonly, "readonly "), (field.is_late, "late ")];
                let words: String = words.iter().filter(|(is, _)| *is).map(|(_, word)| *word).collect();
                format!("{words}{} {name}", world.type_name(&field.ty))
            }
            MemberKind::Constant(ty) => {
                let value = self.written_member(member.owner, name).and_then(|(m, file)| match &m.kind {
                    ast::MemberKind::Field(f) => f.value.as_ref().map(|v| v.span.text(&self.source(file).text)),
                    _ => None,
                });
                let value = value.filter(|v| v.len() < 40).map(|v| format!(" = {v}")).unwrap_or_default();
                format!("const {} {name}{value}", world.type_name(ty))
            }
            MemberKind::Signal(parameters) if parameters.is_empty() => format!("signal {name}"),
            MemberKind::Signal(parameters) => format!("signal {name}({})", parameter_list(world, parameters)),
            MemberKind::Function(function) => {
                format!("{}{}", if member.is_static { "static " } else { "" }, function_code(world, name, function))
            }
            MemberKind::Enum(id) => format!("enum {}", world.enumeration(*id).name),
        }
    }

    /// Something of Godot's that belongs to no class.
    fn godot_code(&self, name: &str, member: &godot::Member) -> String {
        self.member_code(&crate::check::world::from_godot(name, None, member))
    }

    fn class_code(&self, class: ClassId) -> String {
        let world = self.world();
        let script = world.script(class);
        let word = if script.is_some_and(|c| c.is_interface) { "interface" } else { "class" };
        let is_abstract = if script.is_some_and(|c| c.is_abstract) { "abstract " } else { "" };
        let bases = world.parent(class).into_iter().chain(script.iter().flat_map(|c| c.interfaces.iter().copied()));
        let bases: Vec<&str> = bases.map(|c| world.class_name(c)).collect();
        let bases = if bases.is_empty() { String::new() } else { format!(" : {}", bases.join(", ")) };
        format!("{is_abstract}{word} {}{bases}", world.class_name(class))
    }

    /// A member as written in Ember, and its file.
    pub fn written_member(&self, owner: Option<ClassId>, name: &str) -> Option<(&ast::Member, usize)> {
        let owner = owner?;
        let file = self.world().script(owner)?.file;
        let found = self.world().written_members(owner, None).into_iter().find(|m| written_name(m).is_some_and(|n| n.text == name))?;
        Some((found, file))
    }

    /// The `///` text above something, or `##` in GDScript. An `override` without one has that of its parent.
    pub fn doc(&self, thing: &Thing) -> String {
        let world = self.world();
        let written = match thing {
            Thing::Class(class) => world.written(*class).map(|c| c.doc.clone()),
            Thing::State { owner, name } => {
                let members = world.written_members(*owner, None);
                let mut states = members.into_iter().filter(|m| matches!(&m.kind, ast::MemberKind::State(s) if s.name.text == *name));
                states.next().map(|m| m.doc.clone())
            }
            Thing::Member { owner, state, name } => {
                let found = |owner: ClassId| {
                    let members = world.written_members(owner, state.as_deref());
                    members.into_iter().find(|m| written_name(m).is_some_and(|n| n.text == *name)).map(|m| m.doc.clone())
                };
                let own = found(*owner).filter(|d| !d.is_empty());
                own.or_else(|| self.above(*owner).into_iter().filter_map(found).find(|d| !d.is_empty()))
            }
            _ => None,
        };
        if let Some(doc) = written.filter(|d| !d.is_empty()) {
            return doc;
        }
        let is_script = match thing {
            Thing::Class(owner) | Thing::Member { owner, .. } => world.script(*owner).is_some_and(|c| c.language == Language::GDScript),
            _ => false,
        };
        let spot = if is_script { self.definition_of(thing) } else { None };
        let doc = spot.and_then(|s| {
            let text = self.text(&s.path)?;
            let above = text[..s.span.start as usize].lines().rev().skip(1);
            let mut lines: Vec<&str> = above.map_while(|l| l.trim().strip_prefix("##")).map(|l| l.trim()).collect();
            lines.reverse();
            Some(lines.join("\n"))
        });
        doc.unwrap_or_default()
    }
}

/// The name of a member that has one.
pub fn written_name(member: &ast::Member) -> Option<&ast::Name> {
    use ast::MemberKind::*;
    Some(match &member.kind {
        Field(f) => &f.name,
        Function(f) => &f.name,
        Constructor { function, .. } => &function.name,
        Signal { name, .. } => name,
        Enum(e) => &e.name,
        State(s) => &s.name,
        When(_) | Timed(_) => return None,
    })
}

/// `void hit(int amount, Node3D by = null)`
pub fn function_code(world: &World, name: &str, function: &Function) -> String {
    let open = if function.is_open { if function.parameters.is_empty() { "..." } else { ", ..." } } else { "" };
    format!("{} {name}({}{open})", gives_name(world, &function.gives), parameter_list(world, &function.parameters))
}

pub fn gives_name(world: &World, ty: &Type) -> String {
    if *ty == Type::Void { "void".into() } else { world.type_name(ty) }
}

pub fn parameter_list(world: &World, parameters: &[Parameter]) -> String {
    parameters.iter().map(|p| parameter_code(world, p)).collect::<Vec<_>>().join(", ")
}

pub fn parameter_code(world: &World, parameter: &Parameter) -> String {
    let default = match &parameter.default {
        Some(LeftOut::Text(text)) if parameter.optional && !text.is_empty() => format!(" = {text}"),
        _ if parameter.optional => " = ...".into(),
        _ => String::new(),
    };
    format!("{} {}{default}", world.type_name(&parameter.ty), parameter.name)
}

fn value_type_text(name: &str) -> &'static str {
    match name {
        "int" => "A whole number.",
        "float" => "A number with a part after the dot.",
        "bool" => "true or false.",
        "string" => "Text.",
        "Variant" => "Could be anything: check its type before using it.",
        "Dictionary" => "Finds a value by its key.",
        "Action" => "A function that gives nothing back.",
        "Func" => "A function that gives something back: the last type.",
        _ => "",
    }
}

fn add_line(text: &mut String, line: &str) {
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(line);
}

/// At most four digits after the dot.
fn short(value: f64) -> String {
    let text = format!("{value:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}
