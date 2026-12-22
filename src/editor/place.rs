//! Where in the code the cursor is, by the words before it. It doesn't ask the tree: around half-written code that is
//! often wrong, and suggestions are asked for in the middle of writing.

use super::View;
use super::colours::ends_value;
use super::names::Thing;
use crate::ast::Id;
use crate::check::world::Language;
use crate::lexer::{self, Kind, Piece, Token};
use crate::source::Span;
use crate::types::ClassId;
use std::collections::HashMap;

/// What the code around the cursor is.
#[derive(Clone, Debug, PartialEq)]
pub enum Around {
    /// Above the first class
    File,
    /// Directly in a class or state
    Members,
    Enum,
    /// The names between the brackets of a function or signal
    Parameters,
    /// `{ get; set; }` of a field
    Accessors,
    Code,
    /// Between the `{ }` of a `switch`
    Switch,
    /// Between the `{ }` of `new Item { }`. With the place of the `new`.
    Fields(usize),
    /// Between the brackets of a call or value. With the place of the bracket.
    Brackets(usize),
}

struct Frame {
    around: Around,
    class: Option<ClassId>,
    state: Option<String>,
    variables: Vec<Id>,
    /// Ends at the next `;`
    is_line: bool,
}

pub struct Place {
    /// The tokens before the word that is being written.
    pub tokens: Vec<Token>,
    /// The word that is being written, up to the cursor.
    pub word: Span,
    pub around: Around,
    pub class: Option<ClassId>,
    pub state: Option<String>,
    /// The variables that can be used here, the closest last.
    pub variables: Vec<Id>,
    /// The innermost bracket of a call, and how many commas come after it.
    pub call: Option<(usize, usize)>,
    /// The word stands where a statement or member begins.
    pub starts: bool,
}

/// What kind of text the cursor is in.
pub enum Inside {
    Code(Box<Place>),
    /// With the call around it, and what is written of the text so far.
    Text {
        place: Box<Place>,
        written: String,
    },
    /// After the `$` or `%`
    Node {
        place: Box<Place>,
        written: String,
        unique: bool,
    },
    Nothing,
}

impl Place {
    pub fn token(&self, back: usize) -> Option<&Token> {
        self.tokens.get(self.tokens.len().checked_sub(back + 1)?)
    }

    /// The word some tokens before the cursor, 0 for the last one.
    pub fn word_before(&self, back: usize) -> &str {
        self.token(back).map_or("", word_of)
    }

    pub fn sign_before(&self, back: usize) -> &str {
        match self.token(back).map(|t| &t.kind) {
            Some(Kind::Sign(sign)) => sign,
            _ => "",
        }
    }
}

fn word_of(token: &Token) -> &str {
    match &token.kind {
        Kind::Word(word) => word,
        _ => "",
    }
}

impl View<'_, '_> {
    pub fn inside(&self, file: usize, at: u32) -> Inside {
        let source = self.source(file);
        if source.parsed.comments.iter().any(|c| c.span.start < at && at <= c.span.end) {
            return Inside::Nothing;
        }
        let mut tokens = lexer::lex(&source.text).tokens;
        tokens.retain(|t| t.span.start < at && t.kind != Kind::End);
        let Some(last) = tokens.last().cloned() else { return Inside::Code(Box::new(self.place(file, tokens, at))) };
        let is_inside = |span: Span| at < span.end || (at == span.end && !source.text[..at as usize].ends_with('"'));
        let written = |from: u32| Span { start: from.min(at), end: at }.text(&source.text).to_string();
        match &last.kind {
            Kind::Text(_) if is_inside(last.span) || last.span.end == last.span.start + 1 => {
                tokens.pop();
                Inside::Text { written: written(last.span.start + 1), place: Box::new(self.place(file, tokens, at)) }
            }
            Kind::Filled(pieces) if is_inside(last.span) => {
                let hole = pieces.iter().find_map(|p| match p {
                    Piece::Value { span, .. } if span.start <= at && at <= span.end => Some(*span),
                    _ => None,
                });
                let Some(hole) = hole else { return Inside::Nothing };
                tokens.pop();
                let inner = lexer::lex_part(&source.text, Span { end: at, ..hole }).tokens;
                tokens.extend(inner.into_iter().filter(|t| t.kind != Kind::End));
                Inside::Code(Box::new(self.place(file, tokens, at)))
            }
            Kind::NodePath(_) if at <= last.span.end => {
                tokens.pop();
                Inside::Node { written: written(last.span.start + 1), place: Box::new(self.place(file, tokens, at)), unique: false }
            }
            // `$HUD/`: the path goes on, though the `/` could still divide.
            Kind::Sign("/") if at == last.span.end => {
                let path = tokens.len().checked_sub(2).map(|i| tokens[i].clone());
                let path = path.filter(|p| matches!(p.kind, Kind::NodePath(_)) && p.span.end == last.span.start);
                let Some(path) = path else { return Inside::Code(Box::new(self.place(file, tokens, at))) };
                tokens.truncate(tokens.len() - 2);
                Inside::Node { written: written(path.span.start + 1), place: Box::new(self.place(file, tokens, at)), unique: false }
            }
            Kind::Sign("%") if at == last.span.end && !ends_value(&tokens, tokens.len() - 1) => {
                tokens.pop();
                Inside::Node { written: String::new(), place: Box::new(self.place(file, tokens, at)), unique: true }
            }
            Kind::Word(_) | Kind::Quoted(_) if at <= last.span.end => {
                let percent = tokens.len().checked_sub(2).filter(|i| tokens[*i].kind == Kind::Sign("%"));
                let is_node = percent.is_some_and(|i| tokens[i].span.end == last.span.start && !ends_value(&tokens, i));
                if is_node {
                    tokens.truncate(tokens.len() - 2);
                    return Inside::Node { written: written(last.span.start), place: Box::new(self.place(file, tokens, at)), unique: true };
                }
                Inside::Code(Box::new(self.place(file, tokens, at)))
            }
            Kind::Int(_) | Kind::Float(_) | Kind::Seconds(_) | Kind::Degrees(_) if at <= last.span.end => Inside::Nothing,
            _ => Inside::Code(Box::new(self.place(file, tokens, at))),
        }
    }

    fn place(&self, file: usize, mut tokens: Vec<Token>, at: u32) -> Place {
        let mut word = Span { start: at, end: at };
        let mut is_first = false;
        if let Some(last) = tokens.pop_if(|t| matches!(t.kind, Kind::Word(_)) && at <= t.span.end) {
            word.start = last.span.start;
            is_first = last.first;
        } else if let Some(last) = tokens.last() {
            is_first = Span { start: last.span.end, end: at }.text(&self.source(file).text).contains('\n');
        }
        let mut reader = Reader { view: self, file, tokens: &tokens, frames: Vec::new(), pending: Vec::new(), head: None, closed: None };
        let variables: HashMap<u32, Id> = self
            .names(file)
            .iter()
            .filter(|n| n.is_definition)
            .filter_map(|n| if let Thing::Local(_, id) = n.thing { Some((n.span.start, id)) } else { None })
            .collect();
        for i in 0..tokens.len() {
            reader.read(i, &variables);
        }
        if is_first {
            reader.end_head();
        }
        let closed = reader.closed;
        let is_open = |f: &&Frame| !matches!(f.around, Around::Code | Around::Switch);
        let call = reader.frames.iter().rev().take_while(is_open).find_map(|f| match f.around {
            Around::Brackets(i) if tokens[i].kind == Kind::Sign("(") => Some(i),
            _ => None,
        });
        let call = call.map(|open| (open, commas_after(&tokens, open)));
        let variables = reader.frames.iter().flat_map(|f| &f.variables).chain(&reader.pending).copied().collect();
        let (around, class, state) = match reader.frames.pop() {
            Some(frame) => (frame.around, frame.class, frame.state),
            None => (Around::File, None, None),
        };
        let starts = match tokens.last().map(|t| &t.kind) {
            None => true,
            Some(Kind::Sign(sign)) => {
                let ends_head = *sign == ")" && closed.is_some_and(|i| i > 0 && matches!(word_of(&tokens[i - 1]), "if" | "for" | "while"));
                matches!(*sign, ";" | "{" | "}" | "=>") || ends_head || (*sign == "]" && around == Around::Members)
            }
            Some(Kind::Word(word)) if word == "else" => true,
            Some(Kind::Word(word)) if around == Around::Members => MODIFIERS.contains(&word.as_str()) || is_first,
            Some(_) => around == Around::Members && is_first,
        };
        Place { tokens, word, around, class, state, variables, call, starts }
    }
}

const MODIFIERS: &[&str] = &["private", "protected", "static", "const", "readonly", "late", "override", "abstract"];

fn commas_after(tokens: &[Token], open: usize) -> usize {
    let (mut depth, mut commas) = (0, 0);
    for token in &tokens[open + 1..] {
        match &token.kind {
            Kind::Sign("(" | "[" | "{") => depth += 1,
            Kind::Sign(")" | "]" | "}") => depth -= 1,
            Kind::Sign(",") if depth == 0 => commas += 1,
            _ => {}
        }
    }
    commas
}

struct Reader<'a, 'v, 'p> {
    view: &'a View<'v, 'p>,
    file: usize,
    tokens: &'a [Token],
    frames: Vec<Frame>,
    /// Variables between brackets, for the body that follows them.
    pending: Vec<Id>,
    /// The name of a class whose head is being read.
    head: Option<String>,
    /// The place of the last `(` that got its `)`.
    closed: Option<usize>,
}

impl Reader<'_, '_, '_> {
    fn word(&self, i: usize) -> &str {
        self.tokens.get(i).map_or("", word_of)
    }

    fn is_sign(&self, i: usize, sign: &str) -> bool {
        self.tokens.get(i).is_some_and(|t| matches!(&t.kind, Kind::Sign(s) if *s == sign))
    }

    fn around(&self) -> Around {
        self.frames.last().map_or(Around::File, |f| f.around.clone())
    }

    fn push(&mut self, around: Around, is_line: bool) {
        let (class, state) = self.frames.last().map_or((None, None), |f| (f.class, f.state.clone()));
        let takes = matches!(around, Around::Code | Around::Switch);
        let variables = if takes { std::mem::take(&mut self.pending) } else { Vec::new() };
        self.frames.push(Frame { around, class, state, variables, is_line });
    }

    /// The class line is over, without a `{`: the rest of the file is that class.
    fn end_head(&mut self) {
        if let Some(name) = self.head.take() {
            self.push_class(&name);
        }
    }

    fn push_class(&mut self, name: &str) {
        let mut classes = self.view.world().scripts();
        let class = classes.find(|(_, c)| c.language == Language::Ember && c.file == self.file && c.name == name).map(|(id, _)| id);
        self.frames.push(Frame { around: Around::Members, class, state: None, variables: Vec::new(), is_line: false });
    }

    fn read(&mut self, i: usize, variables: &HashMap<u32, Id>) {
        let token = &self.tokens[i];
        if token.first && !self.is_sign(i, "{") && !self.is_sign(i, ":") && !self.is_sign(i, ",") && self.head.is_some() {
            self.end_head();
        }
        if let (Some(id), Some(frame)) = (variables.get(&token.span.start), self.frames.last_mut()) {
            frame.variables.push(*id);
        }
        let around = self.around();
        let sign = match &token.kind {
            Kind::Sign(sign) => *sign,
            Kind::Word(word) => {
                let in_class = matches!(around, Around::File | Around::Members);
                if in_class && matches!(word.as_str(), "class" | "interface") {
                    self.head = Some(self.word(i + 1).to_string());
                } else if around == Around::Members && matches!(word.as_str(), "when" | "after" | "every") && !self.is_name(i) {
                    self.push(Around::Code, true);
                }
                return;
            }
            _ => return,
        };
        match (sign, &around) {
            ("{", _) => self.open(i, &around),
            ("(", Around::Members) => self.push(Around::Parameters, false),
            ("(" | "[", Around::File | Around::Members | Around::Parameters | Around::Enum) => {}
            // Names and not values, as in `when $Door.body_entered(body)`: they belong to the body after them.
            ("(" | "[", _) => self.push(Around::Brackets(i), false),
            (")" | "]", Around::Parameters | Around::Brackets(_)) => {
                if let Some(frame) = self.frames.pop() {
                    self.pending.extend(frame.variables);
                    self.closed = if let Around::Brackets(open) = frame.around { Some(open) } else { None };
                }
            }
            ("=>" | "=", Around::Members) => self.push(Around::Code, true),
            ("=>", Around::Accessors) => self.push(Around::Code, true),
            (";", _) => {
                self.pending.clear();
                while self.frames.last().is_some_and(|f| f.is_line || matches!(f.around, Around::Brackets(_) | Around::Parameters)) {
                    self.frames.pop();
                }
            }
            ("}", _) => {
                while self.frames.last().is_some_and(|f| f.is_line || matches!(f.around, Around::Brackets(_) | Around::Parameters)) {
                    self.frames.pop();
                }
                self.pending.clear();
                let closed = self.frames.pop();
                let is_body = closed.is_some_and(|f| matches!(f.around, Around::Code | Around::Switch));
                if is_body && self.frames.last().is_some_and(|f| f.is_line) {
                    self.frames.pop();
                }
            }
            _ => {}
        }
    }

    /// A game word used as the name of a member: `float after = 1.0;`
    fn is_name(&self, i: usize) -> bool {
        let next = self.tokens.get(i + 1).map(|t| &t.kind);
        matches!(next, Some(Kind::Sign("=" | ";" | "{" | ","))) || (i > 0 && !self.tokens[i].first && !self.word(i - 1).is_empty())
    }

    fn open(&mut self, i: usize, around: &Around) {
        if let Some(name) = self.head.take() {
            return self.push_class(&name);
        }
        let before = i.checked_sub(2).map_or("", |b| self.word(b));
        match around {
            Around::File | Around::Members if before == "enum" => self.push(Around::Enum, false),
            Around::Members if before == "state" => {
                let state = self.word(i - 1).to_string();
                self.push(Around::Members, false);
                self.frames.last_mut().expect("pushed above").state = Some(state);
            }
            // `int health = 5 {` is read as code already: only a field without a value comes here.
            Around::Members if i > 0 && !self.is_sign(i - 1, ")") => self.push(Around::Accessors, false),
            Around::Members | Around::File => self.push(Around::Code, false),
            Around::Accessors => self.push(Around::Code, false),
            _ => self.open_in_code(i),
        }
    }

    fn open_in_code(&mut self, i: usize) {
        let is_accessors = matches!(self.word(i + 1), "get" | "set") && self.frames.last().is_some_and(|f| f.is_line);
        if is_accessors {
            self.frames.pop();
            return self.push(Around::Accessors, false);
        }
        let head = self.closed.filter(|_| i > 0 && self.is_sign(i - 1, ")"));
        if head.is_some_and(|open| open > 0 && self.word(open - 1) == "switch") {
            return self.push(Around::Switch, false);
        }
        // `new Item {` or `new Item("a") {`
        let mut end = head.unwrap_or(i);
        while end > 0 && (!self.word(end - 1).is_empty() || self.is_sign(end - 1, ".")) {
            end -= 1;
            if self.word(end) == "new" {
                return self.push(Around::Fields(end), false);
            }
        }
        let is_value = i > 0
            && (["=", "(", ",", "[", ":", "??", "?"].iter().any(|s| self.is_sign(i - 1, s)) || matches!(self.word(i - 1), "return" | "in"));
        self.push(if is_value { Around::Brackets(i) } else { Around::Code }, false);
    }
}
