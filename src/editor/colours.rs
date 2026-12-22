//! What each word of a file is, for its colour.

use super::View;
use super::names::Thing;
use crate::check::linq;
use crate::check::world::{Language, MemberKind};
use crate::lexer::{self, Kind, Piece, Token};
use crate::parser::{GAME_WORDS, RESERVED};
use crate::source::Span;
use crate::types::Type;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    /// `go`, `after`, `tween`
    GameWord,
    /// `if`, `return`, `class`
    Word,
    Class,
    Interface,
    Enum,
    /// int, Vector3
    ValueType,
    Text,
    Number,
    /// `0.5s`, `90deg`
    Unit,
    Node,
    Comment,
    Field,
    StaticField,
    Constant,
    Variable,
    Function,
    Signal,
    EnumValue,
    State,
    Namespace,
    /// `[Export]`
    Tag,
}

/// The name of each colour, and the closest one that every editor knows.
pub const COLOURS: &[(Colour, &str, &str)] = &[
    (Colour::GameWord, "gameWord", "decorator"),
    (Colour::Word, "keyword", "keyword"),
    (Colour::Class, "class", "class"),
    (Colour::Interface, "interface", "interface"),
    (Colour::Enum, "enum", "enum"),
    (Colour::ValueType, "type", "type"),
    (Colour::Text, "string", "string"),
    (Colour::Number, "number", "number"),
    (Colour::Unit, "unit", "number"),
    (Colour::Node, "nodePath", "macro"),
    (Colour::Comment, "comment", "comment"),
    (Colour::Field, "property", "property"),
    (Colour::StaticField, "staticField", "enumMember"),
    (Colour::Constant, "constant", "enumMember"),
    (Colour::Variable, "variable", "variable"),
    (Colour::Function, "method", "method"),
    (Colour::Signal, "event", "event"),
    (Colour::EnumValue, "enumMember", "enumMember"),
    (Colour::State, "state", "type"),
    (Colour::Namespace, "namespace", "namespace"),
    (Colour::Tag, "tag", "decorator"),
];

/// Words that `RESERVED` doesn't have, because they are fine names elsewhere.
pub(super) const GAME_FUNCTIONS: &[&str] = &["find", "find_all", "cast_ray", "next_frame", "next_physics_frame", "state"];

impl View<'_, '_> {
    /// The coloured parts of a file, in order. None goes over the end of a line.
    pub fn colours(&self, file: usize) -> Vec<(Span, Colour)> {
        let source = self.source(file);
        let meanings: HashMap<u32, Colour> =
            self.names(file).iter().filter_map(|n| Some((n.span.start, self.colour_of(&n.thing)?))).collect();
        let mut out = Vec::new();
        for comment in &source.parsed.comments {
            out.push((comment.span, Colour::Comment));
        }
        colour_tokens(&source.text, &lexer::lex(&source.text).tokens, &meanings, &mut out);
        let mut out: Vec<(Span, Colour)> =
            out.into_iter().flat_map(|(span, colour)| lines_of(&source.text, span).map(move |s| (s, colour))).collect();
        out.sort_by_key(|(span, _)| span.start);
        out
    }

    pub(super) fn colour_of(&self, thing: &Thing) -> Option<Colour> {
        let world = self.world();
        Some(match thing {
            Thing::Local(..) => Colour::Variable,
            Thing::Member { owner, state, name } => {
                let member = self.member(*owner, state.as_deref(), name)?;
                match &member.kind {
                    MemberKind::Field(_) if member.is_static => Colour::StaticField,
                    MemberKind::Field(_) => Colour::Field,
                    MemberKind::Constant(_) => Colour::Constant,
                    MemberKind::Function(_) => Colour::Function,
                    MemberKind::Signal(_) => Colour::Signal,
                    MemberKind::Enum(_) => Colour::Enum,
                }
            }
            Thing::State { .. } => Colour::State,
            Thing::Class(id) if world.script(*id).is_some_and(|c| c.is_interface && c.language == Language::Ember) => Colour::Interface,
            Thing::Class(_) | Thing::Autoload(_) | Thing::Singleton(_) => Colour::Class,
            Thing::Enum(_) => Colour::Enum,
            Thing::EnumValue(..) => Colour::EnumValue,
            Thing::Namespace(_) => Colour::Namespace,
            Thing::ValueType(name) if matches!(name.as_str(), "int" | "float" | "bool" | "string") => Colour::Word,
            Thing::ValueType(_) => Colour::ValueType,
            Thing::ValueMember { of, name } => match world.godot.values.get(of.as_str()).and_then(|v| v.members.get(name.as_str())) {
                Some(crate::godot::Member::Property { .. }) => Colour::Field,
                Some(crate::godot::Member::Constant(_)) => Colour::Constant,
                _ => Colour::Function,
            },
            Thing::Global(name) => match world.godot.globals.get(name.as_str()) {
                Some(crate::godot::Member::Constant(Type::Enum(_))) => Colour::EnumValue,
                Some(crate::godot::Member::Constant(_)) => Colour::Constant,
                Some(crate::godot::Member::Enum(_)) => Colour::Enum,
                _ => Colour::Function,
            },
            Thing::Ember(word) if word.starts_with('[') => Colour::Tag,
            Thing::Ember(word) if GAME_FUNCTIONS.contains(&word.as_str()) => Colour::GameWord,
            Thing::Ember(word) if linq::NAMES.contains(&word.as_str()) => Colour::Function,
            Thing::Ember(word) if matches!(word.as_str(), "load" | "preload" | "range") => Colour::Function,
            Thing::Ember(_) => Colour::Constant,
            // The text or path they are in has a colour of its own.
            Thing::Node { .. } | Thing::File(_) | Thing::Input(_) | Thing::Group(_) => return None,
        })
    }
}

pub(super) fn colour_tokens(text: &str, tokens: &[Token], meanings: &HashMap<u32, Colour>, out: &mut Vec<(Span, Colour)>) {
    let is_sign = |at: Option<usize>, signs: &[&str]| {
        at.and_then(|i| tokens.get(i)).is_some_and(|t| matches!(&t.kind, Kind::Sign(s) if signs.contains(s)))
    };
    for (i, token) in tokens.iter().enumerate() {
        let colour = match &token.kind {
            Kind::Int(_) | Kind::Float(_) => Colour::Number,
            Kind::Seconds(_) | Kind::Degrees(_) => Colour::Unit,
            Kind::Text(_) => Colour::Text,
            Kind::NodePath(_) => Colour::Node,
            Kind::Quoted(_) => Colour::Node,
            Kind::Filled(pieces) => {
                let mut from = token.span.start;
                for piece in pieces {
                    let Piece::Value { span, .. } = piece else { continue };
                    out.push((Span { start: from, end: span.start }, Colour::Text));
                    colour_tokens(text, &lexer::lex_part(text, *span).tokens, meanings, out);
                    from = span.end;
                }
                out.push((Span { start: from, end: token.span.end }, Colour::Text));
                continue;
            }
            Kind::Word(word) => {
                let after_dot = is_sign(i.checked_sub(1), &[".", "?."]);
                let is_unique =
                    is_sign(i.checked_sub(1), &["%"]) && tokens[i - 1].span.end == token.span.start && !ends_value(tokens, i - 1);
                if is_unique {
                    out.push((tokens[i - 1].span, Colour::Node));
                    Colour::Node
                } else if let Some(colour) = meanings.get(&token.span.start) {
                    *colour
                } else if after_dot {
                    if is_sign(Some(i + 1), &["("]) { Colour::Function } else { Colour::Field }
                } else if word == "await" || (GAME_WORDS.contains(&word.as_str()) && !matches!(word.as_str(), "get" | "set")) {
                    Colour::GameWord
                } else if RESERVED.contains(&word.as_str()) || matches!(word.as_str(), "get" | "set") {
                    Colour::Word
                } else {
                    // Nobody knows it: there is an error under it already.
                    continue;
                }
            }
            Kind::Sign(_) | Kind::End => continue,
        };
        out.push((token.span, colour));
    }
}

/// Whether a value ends right before this token, so a `%` here divides.
pub(super) fn ends_value(tokens: &[Token], at: usize) -> bool {
    let Some(before) = at.checked_sub(1).map(|i| &tokens[i]) else { return false };
    let is_member = at.checked_sub(2).is_some_and(|i| matches!(tokens[i].kind, Kind::Sign("." | "?.")));
    match &before.kind {
        Kind::Sign(sign) => matches!(*sign, ")" | "]" | "}"),
        Kind::Word(word) => {
            !RESERVED.contains(&word.as_str()) && !GAME_WORDS.contains(&word.as_str())
                || matches!(word.as_str(), "this" | "state")
                || is_member
        }
        Kind::End => false,
        _ => true,
    }
}

/// The part of each line, for something that goes over several.
fn lines_of(text: &str, span: Span) -> impl Iterator<Item = Span> {
    let mut at = span.start as usize;
    let mut out = Vec::new();
    for line in span.text(text).split_inclusive('\n') {
        let part = Span::new(at, at + line.trim_end_matches(['\n', '\r']).len());
        if part.end > part.start {
            out.push(part);
        }
        at += line.len();
    }
    out.into_iter()
}
