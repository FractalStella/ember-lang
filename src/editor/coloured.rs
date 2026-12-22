//! What shows when you point at something: its tooltip and the problems under it, coloured like the code.

use super::View;
use super::colours::{self, Colour};
use super::names::{Named, Thing};
use crate::check::world::{Language, Place};
use crate::lexer::{self, Kind, Token};
use crate::parser::{GAME_WORDS, RESERVED};
use crate::source::{Level, Problem, Span};
use crate::types::Type;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Code,
    Text,
    Error,
    Warning,
    Hint,
}

/// Lines that belong together, in pieces of one colour. A piece without one is plain text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    pub parts: Vec<(String, Option<Colour>)>,
}

impl View<'_, '_> {
    /// The tooltip first, the problems below it, as in Visual Studio.
    pub fn pointed_at(&self, file: usize, at: u32) -> Option<(Span, Vec<Block>)> {
        let path = self.source(file).path.as_str();
        let mut blocks = Vec::new();
        let mut place = None;
        if let Some(tooltip) = self.tooltip(path, at) {
            blocks.push(Block { kind: BlockKind::Code, parts: self.code_parts(&tooltip.code, file, self.named_at(path, at)) });
            if !tooltip.text.is_empty() {
                blocks.push(Block { kind: BlockKind::Text, parts: self.message_parts(&tooltip.text, file, None) });
            }
            place = Some(tooltip.span);
        }
        let is_here = |span: Span| span.start <= at && at < span.end.max(span.start + 1);
        let mut problems: Vec<&Problem> = self.checked.problems.files[file].iter().filter(|p| is_here(p.span)).collect();
        problems.sort_by_key(|p| !p.is_error());
        for problem in problems {
            let kind = if problem.level == Level::Error { BlockKind::Error } else { BlockKind::Warning };
            blocks.push(Block { kind, parts: self.message_parts(&problem.message, file, Some(problem.span)) });
            place = place.or(Some(problem.span));
        }
        for (_, span, message) in self.could_be_private(&[file]).into_iter().filter(|h| is_here(h.1)) {
            blocks.push(Block { kind: BlockKind::Hint, parts: self.message_parts(&message, file, Some(span)) });
            place = place.or(Some(span));
        }
        Some((place?, blocks))
    }

    /// The code of a tooltip. It's not in any file, so what its names are comes from how it's written.
    fn code_parts(&self, code: &str, file: usize, named: Option<&Named>) -> Vec<(String, Option<Colour>)> {
        match named.map(|n| &n.thing) {
            Some(Thing::File(_)) => return vec![(code.to_string(), Some(Colour::Text))],
            Some(Thing::Node { .. }) => {
                let (class, name) = code.split_once(' ').unwrap_or((code, ""));
                return vec![(class.to_string(), Some(Colour::Class)), (format!(" {name}"), Some(Colour::Node))];
            }
            _ => {}
        }
        let own = named.and_then(|n| Some((n.span.text(&self.source(file).text), self.colour_of(&n.thing)?)));
        let tokens = lexer::lex(code).tokens;
        let mut meanings = HashMap::new();
        for (i, token) in tokens.iter().enumerate() {
            let Kind::Word(word) = &token.kind else { continue };
            if let Some(colour) = self.word_in_code(&tokens, i, word, file, own) {
                meanings.insert(token.span.start, colour);
            }
        }
        let mut coloured = Vec::new();
        colours::colour_tokens(code, &tokens, &meanings, &mut coloured);
        parts(code, coloured)
    }

    fn word_in_code(&self, tokens: &[Token], i: usize, word: &str, file: usize, own: Option<(&str, Colour)>) -> Option<Colour> {
        let word_at =
            |i: Option<usize>| i.and_then(|i| tokens.get(i)).and_then(|t| if let Kind::Word(w) = &t.kind { Some(w) } else { None });
        let sign_at =
            |i: Option<usize>| i.and_then(|i| tokens.get(i)).and_then(|t| if let Kind::Sign(s) = t.kind { Some(s) } else { None });
        let (before, after) = (i.checked_sub(1), Some(i + 1));
        // `Door Door`: the first one is the type.
        let is_word = |w: &str| RESERVED.contains(&w) || GAME_WORDS.contains(&w);
        let is_type = word_at(after).is_some_and(|w| !is_word(w)) || matches!(sign_at(after), Some("?" | "[" | "<" | ">"));
        if let Some((name, colour)) = own.filter(|_| !is_type)
            && name == word
        {
            return Some(colour);
        }
        if is_word(word) {
            return None;
        }
        if colours::GAME_FUNCTIONS.contains(&word) {
            return Some(Colour::GameWord);
        }
        if word_at(Some(0)).is_some_and(|w| w == "using" || w == "namespace") {
            return Some(Colour::Namespace);
        }
        if sign_at(before) == Some(".") {
            let owner = i.checked_sub(2).and_then(|o| word_at(Some(o)));
            return owner.and_then(|o| self.type_colour(o, file)).filter(|c| *c == Colour::Enum).map(|_| Colour::EnumValue);
        }
        if sign_at(after) == Some("(") {
            return Some(Colour::Function);
        }
        if word_at(before).is_some_and(|w| w == "state" || w == "go") {
            return Some(Colour::State);
        }
        // `enum Kind { Food, Key }`
        if sign_at(before).is_some_and(|s| s == "{" || s == ",") && word_at(Some(0)).is_some_and(|w| w == "enum") {
            return Some(Colour::EnumValue);
        }
        let known = self.type_colour(word, file);
        known.or(Some(if is_type || word.starts_with(char::is_uppercase) { Colour::Class } else { Colour::Variable }))
    }

    /// The colour of a type, by its name.
    fn type_colour(&self, name: &str, file: usize) -> Option<Colour> {
        if matches!(name, "int" | "float" | "bool" | "string") {
            return Some(Colour::Word);
        }
        // Other types with a small letter would be found in plain words.
        if !name.starts_with(char::is_uppercase) {
            return None;
        }
        let class = self.world().scripts().find(|(_, c)| c.file == file && c.language == Language::Ember).map(|(id, _)| id);
        Some(match self.world().type_named(name, Place { file, class })? {
            Type::Class(class) => self.colour_of(&Thing::Class(class))?,
            Type::Enum(_) => Colour::Enum,
            _ => Colour::ValueType,
        })
    }

    /// A message: the names in it have the colour they have in the code. `at` is the code it's about.
    fn message_parts(&self, message: &str, file: usize, at: Option<Span>) -> Vec<(String, Option<Colour>)> {
        let near = at.map(|span| self.names_near(file, span)).unwrap_or_default();
        let mut coloured = Vec::new();
        let mut before = "";
        let mut was_example = false;
        for span in pieces(message) {
            let piece = span.text(message);
            let rest = &message[span.end as usize..];
            let inside = Span { start: span.start + 1, end: span.end.saturating_sub(1).max(span.start + 1) };
            // `use late or readonly`
            let is_example = matches!(before, "" | "write" | "use" | "add" | "call") || (before == "or" && was_example);
            let word = piece.split(['.', '/', ':']).next().unwrap_or_default();
            let word = Span { start: span.start, end: span.start + word.len() as u32 };
            let name = word.text(message);
            if piece.starts_with('"') {
                coloured.push((inside, named_by(before).or(near.get(inside.text(message)).copied()).unwrap_or(Colour::Variable)));
            } else if piece.starts_with("$\"") {
                coloured.push((span, Colour::Text));
            } else if piece.starts_with('$') {
                coloured.push((span, Colour::Node));
            } else if piece.starts_with('[') {
                coloured.push((inside, Colour::Tag));
            } else if is_file(piece) {
                coloured.push((span, Colour::Text));
            } else if piece.starts_with(|c: char| c.is_ascii_digit()) && piece.ends_with(['s', 'g']) {
                coloured.push((span, Colour::Unit));
            } else if rest.starts_with('(') {
                let name = piece.rfind('.').map_or(0, |dot| dot + 1) as u32;
                if piece.starts_with("base.") {
                    coloured.push((word, Colour::Word));
                }
                coloured.push((Span { start: span.start + name, end: span.end }, Colour::Function));
            } else if let Some(colour) = self.type_colour(name, file).filter(|_| name != "A").or(near.get(name).copied()) {
                coloured.push((word, colour));
                if word.end < span.end {
                    let member = if colour == Colour::Enum { Colour::EnumValue } else { Colour::Field };
                    coloured.push((Span { start: word.end + 1, end: span.end }, member));
                }
            } else if is_example && GAME_WORDS.contains(&name) {
                coloured.push((word, Colour::GameWord));
            } else if is_example && RESERVED.contains(&name) && !matches!(name, "this" | "or" | "and") {
                coloured.push((word, Colour::Word));
            }
            was_example = is_example || (was_example && piece == "or");
            before = piece;
        }
        parts(message, coloured)
    }

    /// The names on the lines of a problem. Words like `if` are left out: in a message they are plain English.
    fn names_near(&self, file: usize, span: Span) -> HashMap<&str, Colour> {
        let text = self.source(file).text.as_str();
        let start = text[..span.start as usize].rfind('\n').map_or(0, |i| i + 1) as u32;
        let end = text[span.end as usize..].find('\n').map_or(text.len(), |i| span.end as usize + i) as u32;
        let mut out = HashMap::new();
        for (word, colour) in self.colours(file).into_iter().filter(|(s, _)| start <= s.start && s.end <= end) {
            let is_inside = span.start <= word.start && word.end <= span.end;
            let is_name = match colour {
                Colour::Word | Colour::Comment | Colour::Text | Colour::Number | Colour::Unit => false,
                Colour::GameWord => is_inside,
                _ => true,
            };
            let word = word.text(text);
            if is_name && word != "a" {
                out.insert(word, colour);
            }
        }
        out
    }
}

/// What a name in quotes is, by the word before it: `has no node "Flam"`.
fn named_by(word: &str) -> Option<Colour> {
    Some(match word {
        "node" => Colour::Node,
        "state" => Colour::State,
        "signal" => Colour::Signal,
        "function" => Colour::Function,
        "field" => Colour::Field,
        "type" => Colour::Class,
        "value" => Colour::EnumValue,
        "tag" => Colour::Tag,
        _ => return None,
    })
}

fn is_file(piece: &str) -> bool {
    let endings = [".ember", ".tscn", ".tres", ".gd", ".cs"];
    piece.starts_with("res://") || endings.iter().any(|e| piece.ends_with(e))
}

/// The words of a message. What's in quotes or brackets, a path, and `Kind.Food` are one piece.
fn pieces(message: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(first) = message[at..].chars().next() {
        let rest = &message[at..];
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let closed = |from: usize, sign: char| rest[from..].find(sign).map(|i| from + i + 1);
        let length = match first {
            '"' => closed(1, '"'),
            '$' if rest.starts_with("$\"") => closed(2, '"'),
            '[' => closed(1, ']').filter(|end| rest[1..end - 1].chars().all(is_word)),
            '$' => Some(rest[1..].find(|c| !is_word(c) && c != '/').unwrap_or(rest.len() - 1) + 1),
            c if is_word(c) => {
                let end = rest.find(|c| !is_word(c) && !matches!(c, '.' | '/' | ':')).unwrap_or(rest.len());
                Some(rest[..end].trim_end_matches(['.', '/', ':']).len())
            }
            _ => None,
        };
        match length {
            Some(length) => {
                out.push(Span::new(at, at + length));
                at += length;
            }
            None => at += first.len_utf8(),
        }
    }
    out
}

/// The whole text in pieces, from only the coloured ones.
fn parts(text: &str, coloured: Vec<(Span, Colour)>) -> Vec<(String, Option<Colour>)> {
    let mut out = Vec::new();
    let mut at = 0;
    for (span, colour) in coloured {
        if span.start > at {
            out.push((Span { start: at, end: span.start }.text(text).to_string(), None));
        }
        out.push((span.text(text).to_string(), Some(colour)));
        at = span.end;
    }
    if (at as usize) < text.len() {
        out.push((text[at as usize..].to_string(), None));
    }
    out
}
