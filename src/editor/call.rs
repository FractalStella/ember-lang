//! The parameters of a call, shown while its values are typed.

use super::View;
use super::help;
use super::hover::parameter_code;
use super::names::Thing;
use super::place::{Inside, Place};
use crate::ast::ValueKind;
use crate::check::notes::Use;
use crate::check::world::MemberKind;
use crate::godot::{self, Parameter};
use crate::types::Type;

/// One way to call a function.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shape {
    /// `hit(int amount, Node3D by = null)`
    pub label: String,
    /// The parameters, as they are in the label.
    pub parameters: Vec<String>,
    pub names: Vec<String>,
    pub doc: String,
}

pub struct CallHelp {
    pub shapes: Vec<Shape>,
    /// The one that fits what is written so far.
    pub shape: usize,
    /// The parameter the cursor is at.
    pub parameter: usize,
}

impl View<'_, '_> {
    pub fn call_help(&self, path: &str, at: u32) -> Option<CallHelp> {
        let file = self.file(path)?;
        let place = match self.inside(file, at) {
            Inside::Code(place) | Inside::Text { place, .. } | Inside::Node { place, .. } => place,
            Inside::Nothing => return None,
        };
        let (open, commas) = place.call?;
        let shapes = self.shapes(file, &place, open);
        let shape = shapes.iter().position(|s| s.parameters.len() > commas).unwrap_or(0);
        let named =
            place.tokens[open + 1..].iter().rposition(|t| t.kind == crate::lexer::Kind::Sign(",")).map_or(open + 1, |i| open + 2 + i);
        let word = place.tokens.get(named).map_or("", |t| t.span.text(&self.source(file).text));
        let is_named = matches!(place.tokens.get(named + 1).map(|t| &t.kind), Some(crate::lexer::Kind::Sign(":")));
        let by_name = shapes.get(shape)?.names.iter().position(|n| is_named && n == word);
        Some(CallHelp { parameter: by_name.unwrap_or(commas), shapes, shape })
    }

    /// The ways to call what stands before a `(`.
    pub(super) fn shapes(&self, file: usize, place: &Place, open: usize) -> Vec<Shape> {
        let world = self.world();
        let Some(before) = open.checked_sub(1).map(|i| &place.tokens[i]) else { return Vec::new() };
        let name = before.span.text(&self.source(file).text);
        let shape = |name: &str, parameters: &[Parameter], doc: String| {
            let shown: Vec<String> = parameters.iter().map(|p| parameter_code(world, p)).collect();
            let names = parameters.iter().map(|p| p.name.to_string()).collect();
            Shape { label: format!("{name}({})", shown.join(", ")), parameters: shown, names, doc }
        };
        if name == "base" {
            let parent = place.class.and_then(|c| world.parent(c));
            let parameters = parent.and_then(|p| world.line(p).find_map(|c| world.script(c)?.constructor.clone()));
            return parameters.map(|p| shape(name, &p, String::new())).into_iter().collect();
        }
        let Some(named) = self.names(file).iter().find(|n| n.span == before.span) else { return Vec::new() };
        let function = |member: &godot::Member| match member {
            godot::Member::Function(f) => vec![shape(name, &f.parameters, String::new())],
            _ => Vec::new(),
        };
        match &named.thing {
            Thing::Member { owner, state, name } => match self.member(*owner, state.as_deref(), name).map(|m| m.kind) {
                Some(MemberKind::Function(f)) => vec![shape(name, &f.parameters, self.doc(&named.thing))],
                Some(MemberKind::Field(field)) => typed_shape(self, name, &field.ty),
                _ => Vec::new(),
            },
            Thing::Class(class) => {
                let parameters = world.line(*class).find_map(|c| world.script(c)?.constructor.clone());
                vec![shape(name, &parameters.unwrap_or_else(|| [].into()), self.doc(&named.thing))]
            }
            Thing::ValueType(name) => {
                let constructors = world.godot.values.get(name.as_str()).map(|v| v.constructors.as_slice()).unwrap_or_default();
                constructors.iter().map(|p| shape(name, p, String::new())).collect()
            }
            Thing::ValueMember { of, name } if of == "Signal" && name == "emit" => self.sent(file, named.id),
            Thing::ValueMember { of, name } => {
                world.godot.values.get(of.as_str()).and_then(|v| v.members.get(name.as_str())).map(function).unwrap_or_default()
            }
            Thing::Global(name) => world.godot.globals.get(name.as_str()).map(function).unwrap_or_default(),
            Thing::Local(file, id) => {
                let local = self.checked.notes[*file].locals.get(id);
                local.map(|l| typed_shape(self, &l.name, &l.ty)).unwrap_or_default()
            }
            Thing::Ember(word) => match help::tooltip(word) {
                Some((usage, text)) if usage.contains('(') => vec![from_usage(usage, text)],
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// `died.emit(` takes what the signal sends.
    fn sent(&self, file: usize, id: Option<crate::ast::Id>) -> Vec<Shape> {
        let mut found = Vec::new();
        super::each_value(self.source(file), &mut |value| {
            let ValueKind::Member { target, .. } = &value.kind else { return };
            if Some(value.id) == id
                && let Some(Use::Member { member, .. }) = self.checked.notes[file].uses.get(&target.id)
                && let MemberKind::Signal(parameters) = &member.kind
            {
                let shown: Vec<String> = parameters.iter().map(|p| parameter_code(self.world(), p)).collect();
                let names = parameters.iter().map(|p| p.name.to_string()).collect();
                found.push(Shape { label: format!("emit({})", shown.join(", ")), parameters: shown, names, doc: String::new() });
            }
        });
        found
    }
}

/// A variable with a function in it: its parameters have no names.
fn typed_shape(view: &View, name: &str, ty: &Type) -> Vec<Shape> {
    let Type::Function(signature) = ty.solid() else { return Vec::new() };
    let parameters: Vec<String> = signature.parameters.iter().map(|p| view.world().type_name(p)).collect();
    vec![Shape { label: format!("{name}({})", parameters.join(", ")), parameters, names: Vec::new(), doc: String::new() }]
}

/// From `cast_ray(from, to, ignore: this)`
fn from_usage(usage: &str, doc: String) -> Shape {
    let from = usage.find('(').map_or(0, |i| i + 1);
    let to = usage.rfind(')').unwrap_or(usage.len());
    let label = usage[usage.find(|c| c != ' ').unwrap_or(0)..=to.min(usage.len() - 1)].trim_start_matches("await ").to_string();
    let parameters: Vec<String> = usage[from..to].split(", ").filter(|p| !p.is_empty()).map(|p| p.to_string()).collect();
    Shape { label, parameters, names: Vec::new(), doc }
}
