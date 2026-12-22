//! The names in GDScript files that Ember knows, for finding references and renaming. GDScript doesn't have to say the type
//! of a variable: where that leaves doubt, the place goes to `unsure`.

use super::find::path_parts;
use super::names::{Named, Thing, text_meaning};
use crate::check::world::{Language, MemberKind, World};
use crate::source::Span;
use crate::types::{ClassId, Type};
use std::collections::HashMap;

/// The names in a file that isn't Ember's.
#[derive(Default)]
pub struct Others {
    pub sure: Vec<Named>,
    /// Words that could be the name of anything.
    pub unsure: Vec<(Span, String)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Word,
    /// Without its quotes
    Text,
    Sign(char),
}

#[derive(Clone, Copy)]
struct Token {
    kind: Kind,
    span: Span,
    /// The first on its line, with how far it stands from the left.
    indent: Option<usize>,
}

pub fn read(world: &World, path: &str, text: &str) -> Others {
    let Some(class) = world.by_path.get(path).copied() else { return Others::default() };
    let mut reader = Reader { world, text, tokens: cut(text), at: 0, class, locals: HashMap::new(), depth: 0, out: Others::default() };
    reader.class_body(0);
    reader.out
}

fn cut(text: &str) -> Vec<Token> {
    let mut out = Vec::new();
    let mut at = 0;
    let (mut line_start, mut is_first) = (0, true);
    while let Some(c) = text[at..].chars().next() {
        let start = at;
        let rest = &text[at..];
        let kind = if c == '\n' {
            at += 1;
            (line_start, is_first) = (at, true);
            continue;
        } else if c.is_whitespace() {
            at += c.len_utf8();
            continue;
        } else if c == '#' {
            at += rest.find('\n').unwrap_or(rest.len());
            continue;
        } else if c == '"' || c == '\'' {
            let quotes = if rest.starts_with("\"\"\"") || rest.starts_with("'''") { 3 } else { 1 };
            let (open, inside) = rest.split_at(quotes);
            let mut skip = false;
            let end = inside.char_indices().find(|(i, c)| {
                let ends = !skip && inside[*i..].starts_with(open);
                skip = !skip && *c == '\\';
                ends
            });
            let length = end.map_or(inside.len(), |(i, _)| i);
            at += quotes + length + end.map_or(0, |_| quotes);
            let span = Span::new(start + quotes, start + quotes + length);
            out.push(Token { kind: Kind::Text, span, indent: is_first.then_some(start - line_start) });
            is_first = false;
            continue;
        } else if c.is_alphanumeric() || c == '_' {
            at += rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
            Kind::Word
        } else {
            at += c.len_utf8();
            Kind::Sign(c)
        };
        out.push(Token { kind, span: Span::new(start, at), indent: is_first.then_some(start - line_start) });
        is_first = false;
    }
    out
}

/// More brackets inside each other than any real script has. Going deeper would use up the memory for calls.
const DEEPEST: usize = 100;

struct Reader<'a, 'p> {
    world: &'a World<'p>,
    text: &'a str,
    tokens: Vec<Token>,
    at: usize,
    class: ClassId,
    /// `None` when the script doesn't say the type.
    locals: HashMap<String, Option<Type>>,
    /// How many values the one being read is inside of.
    depth: usize,
    out: Others,
}

impl<'a> Reader<'a, '_> {
    fn token(&self, ahead: usize) -> Option<Token> {
        self.tokens.get(self.at + ahead).copied()
    }

    fn word(&self, ahead: usize) -> &'a str {
        self.token(ahead).filter(|t| t.kind == Kind::Word).map_or("", |t| t.span.text(self.text))
    }

    fn is_sign(&self, ahead: usize, sign: char) -> bool {
        self.token(ahead).is_some_and(|t| t.kind == Kind::Sign(sign))
    }

    fn add(&mut self, span: Span, thing: Thing, is_definition: bool) {
        self.out.sure.push(Named { span, thing, is_definition, id: None });
    }

    /// A class, up to the first line that stands further to the left than `indent`.
    fn class_body(&mut self, indent: usize) {
        while let Some(token) = self.token(0) {
            if token.indent.is_some_and(|i| i < indent) {
                return;
            }
            let is_member = token.indent == Some(indent) || self.at == 0;
            if is_member {
                self.locals.clear();
            }
            // `static var`, `@export var`
            let before = self.at;
            match self.word(0) {
                "class_name" => {
                    self.at += 1;
                    if let Some(name) = self.token(0) {
                        self.add(name.span, Thing::Class(self.class), true);
                        self.at += 1;
                    }
                }
                "class" if is_member => self.inner_class(),
                "var" | "const" | "signal" | "func" if !self.word(1).is_empty() && self.is_at_edge(indent) => {
                    let is_function = matches!(self.word(0), "func" | "signal");
                    self.at += 1;
                    let (name, span) = (self.word(0).to_string(), self.tokens[self.at].span);
                    self.add(span, Thing::Member { owner: self.class, state: None, name }, true);
                    self.at += 1;
                    if is_function {
                        self.parameters();
                    }
                }
                "enum" if is_member => self.enumeration(),
                _ => _ = self.expression(),
            }
            if self.at == before {
                self.at += 1;
            }
        }
    }

    /// Whether this line belongs to the class itself and not to a function.
    fn is_at_edge(&self, indent: usize) -> bool {
        self.tokens[..=self.at].iter().rev().find_map(|t| t.indent) == Some(indent)
    }

    fn inner_class(&mut self) {
        let name = self.word(1);
        let inner = self.world.scripts().find(|(_, c)| c.outer == Some(self.class) && c.name == name).map(|(id, _)| id);
        self.at += 2;
        while self.token(0).is_some_and(|t| t.indent.is_none()) {
            self.expression();
        }
        let (Some(inner), Some(indent)) = (inner, self.token(0).and_then(|t| t.indent)) else { return };
        let outer = std::mem::replace(&mut self.class, inner);
        self.class_body(indent);
        self.class = outer;
    }

    fn enumeration(&mut self) {
        self.at += 1;
        let name = self.word(0);
        let member = self.world.script(self.class).and_then(|c| c.members.get(name));
        let id = member.and_then(|m| if let MemberKind::Enum(id) = m.kind { Some(id) } else { None });
        if let Some(id) = id {
            self.add(self.tokens[self.at].span, Thing::Enum(id), true);
            self.at += 1;
        }
        if !self.is_sign(0, '{') {
            return;
        }
        let mut expects_name = true;
        self.at += 1;
        while let Some(token) = self.token(0).filter(|t| t.kind != Kind::Sign('}')) {
            if expects_name && token.kind == Kind::Word {
                let name = self.word(0).to_string();
                let owner = self.class;
                let thing = id.map_or(Thing::Member { owner, state: None, name: name.clone() }, |id| Thing::EnumValue(id, name));
                self.add(token.span, thing, true);
            }
            expects_name = token.kind == Kind::Sign(',');
            self.at += 1;
        }
        self.at += 1;
    }

    /// `(target: Enemy, amount := 5)`
    fn parameters(&mut self) {
        if !self.is_sign(0, '(') {
            return;
        }
        self.at += 1;
        while self.token(0).is_some() && !self.is_sign(0, ')') {
            if self.word(0).is_empty() {
                self.at += 1;
                continue;
            }
            self.declaration();
            while self.token(0).is_some() && !self.is_sign(0, ')') && !self.is_sign(0, ',') {
                self.expression();
            }
        }
        self.at += 1;
    }

    /// `name: Type = value`, from the name on.
    fn declaration(&mut self) {
        let name = self.word(0).to_string();
        self.at += 1;
        let mut ty = None;
        if self.is_sign(0, ':') {
            self.at += 1;
            if self.is_sign(0, '=') {
                self.at += 1;
                ty = self.expression();
            } else {
                ty = self.written_type();
            }
        }
        self.locals.insert(name, ty);
    }

    fn written_type(&mut self) -> Option<Type> {
        self.deeper(Reader::whole_type)
    }

    fn deeper(&mut self, read: fn(&mut Self) -> Option<Type>) -> Option<Type> {
        if self.depth == DEEPEST {
            self.at += 1;
            return None;
        }
        self.depth += 1;
        let ty = read(self);
        self.depth -= 1;
        ty
    }

    fn whole_type(&mut self) -> Option<Type> {
        let start = self.token(0)?.span;
        let mut end = start;
        let mut class = None;
        while !self.word(0).is_empty() {
            end = self.tokens[self.at].span;
            class = self.world.class_named(self.word(0), usize::MAX);
            if let Some(class) = class {
                self.add(end, Thing::Class(class), false);
            }
            self.at += 1;
            if self.is_sign(0, '[') {
                self.at += 1;
                let item = self.written_type();
                self.at += 1;
                return item.map(Type::list);
            }
            if !self.is_sign(0, '.') {
                break;
            }
            self.at += 1;
        }
        let written = start.to(end).text(self.text);
        class.map(Type::Class).or_else(|| Some(self.world.script_type(Some(written), self.class)).filter(|t| *t != Type::Variant))
    }

    /// One value with everything after its dots, or one sign. Gives its type when that is known.
    fn expression(&mut self) -> Option<Type> {
        self.deeper(Reader::value)
    }

    fn value(&mut self) -> Option<Type> {
        let token = self.token(0)?;
        let mut ty = match token.kind {
            Kind::Text => {
                self.text_value(token.span);
                self.at += 1;
                return None;
            }
            Kind::Sign('(') => {
                self.at += 1;
                let ty = self.until(')');
                self.at += 1;
                ty
            }
            Kind::Sign('$' | '%') if !self.word(1).is_empty() && self.tokens[self.at + 1].span.start == token.span.end => {
                // A node: any type.
                self.at += 2;
                while self.is_sign(0, '/') && !self.word(1).is_empty() && self.touches() {
                    self.at += 2;
                }
                None
            }
            Kind::Sign(_) => {
                self.at += 1;
                return None;
            }
            Kind::Word => match self.word(0) {
                "var" | "const" if !self.word(1).is_empty() => {
                    self.at += 1;
                    self.declaration();
                    return None;
                }
                "for" if !self.word(1).is_empty() => {
                    self.at += 1;
                    self.declaration();
                    return None;
                }
                "func" => {
                    self.at += 1;
                    self.parameters();
                    return None;
                }
                "as" | "is" => {
                    self.at += 1;
                    return self.written_type();
                }
                _ => self.first_name(token),
            },
        };
        self.after_dots(&mut ty);
        if self.word(0) == "as" {
            self.at += 1;
            ty = self.written_type();
        }
        ty
    }

    /// Whether the next sign stands right against the word before it.
    fn touches(&self) -> bool {
        self.tokens[self.at - 1].span.end == self.tokens[self.at].span.start
    }

    fn until(&mut self, close: char) -> Option<Type> {
        let mut last = None;
        let mut count = 0;
        while self.token(0).is_some() && !self.is_sign(0, close) {
            last = self.expression();
            count += 1;
        }
        // `(node as Enemy)` has the type of its end. For `(a + b)` nobody knows.
        last.filter(|_| count == 1)
    }

    fn text_value(&mut self, span: Span) {
        let text = span.text(self.text);
        if let Some(function) = self.at.checked_sub(2).filter(|_| self.is_after('(')).map(|i| self.tokens[i]) {
            let name = function.span.text(self.text);
            if let Some(make) = text_meaning(name, 0).filter(|_| function.kind == Kind::Word) {
                return self.add(span, make(text.to_string()), false);
            }
        }
        // `NodePath("Door:is_open")`
        self.out.unsure.extend(path_parts(span, self.text).map(|part| (part, part.text(self.text).to_string())));
    }

    fn is_after(&self, sign: char) -> bool {
        self.at > 0 && self.tokens[self.at - 1].kind == Kind::Sign(sign)
    }

    /// The name a value starts with.
    fn first_name(&mut self, token: Token) -> Option<Type> {
        let name = self.word(0);
        self.at += 1;
        match name {
            "self" => return Some(Type::Class(self.class)),
            "super" => return self.world.parent(self.class).map(Type::Class),
            _ => {}
        }
        if let Some(ty) = self.locals.get(name) {
            return ty.clone();
        }
        if let Some(member) = self.world.member(self.class, name) {
            return self.member(token.span, member);
        }
        let outer = self.world.script(self.class).and_then(|c| c.outer);
        if let Some(member) = outer.and_then(|o| self.world.member(o, name)) {
            return self.member(token.span, member);
        }
        if let Some(ty) = self.world.autoloads.get(name) {
            self.add(token.span, Thing::Autoload(name.to_string()), false);
            return Some(ty.clone()).filter(|t| !t.is_unknown());
        }
        if let Some(class) = self.world.class_named(name, usize::MAX) {
            self.add(token.span, Thing::Class(class), false);
            return Some(Type::Name(Type::Class(class).into()));
        }
        // One of Godot's functions, a word of GDScript, or a mistake. Nothing of Ember's.
        Some(Type::Unknown)
    }

    fn member(&mut self, span: Span, member: crate::check::world::Member) -> Option<Type> {
        let ty = match &member.kind {
            MemberKind::Field(field) => field.ty.clone(),
            MemberKind::Constant(ty) => ty.clone(),
            MemberKind::Function(function) if self.is_sign(0, '(') => function.gives.clone(),
            MemberKind::Function(_) | MemberKind::Signal(_) => Type::Unknown,
            MemberKind::Enum(id) => {
                self.add(span, Thing::Enum(*id), false);
                return Some(Type::Name(Type::Enum(*id).into()));
            }
        };
        if let Some(owner) = member.owner.filter(|o| self.world.script(*o).is_some_and(|c| c.language != Language::Runtime)) {
            self.add(span, Thing::Member { owner, state: None, name: member.name }, false);
        }
        Some(ty).filter(|t| *t != Type::Variant)
    }

    /// `.hit(5).position[0]`
    fn after_dots(&mut self, ty: &mut Option<Type>) {
        loop {
            if self.is_sign(0, '(') {
                self.at += 1;
                self.until(')');
                self.at += 1;
            } else if self.is_sign(0, '[') && self.touches() {
                self.at += 1;
                self.until(']');
                self.at += 1;
                *ty = match ty.take() {
                    Some(Type::List(item)) => Some((*item).clone()).filter(|t| *t != Type::Variant),
                    Some(Type::Dictionary(pair)) => Some(pair.1.clone()).filter(|t| *t != Type::Variant),
                    other => other,
                };
            } else if self.is_sign(0, '.') && !self.word(1).is_empty() {
                let (name, span) = (self.word(1).to_string(), self.tokens[self.at + 1].span);
                self.at += 2;
                *ty = self.after_dot(ty.take(), name, span);
            } else {
                return;
            }
        }
    }

    fn after_dot(&mut self, target: Option<Type>, name: String, span: Span) -> Option<Type> {
        let Some(target) = target else {
            self.out.unsure.push((span, name));
            return None;
        };
        let (target, is_type) = match target.solid() {
            Type::Name(inner) => ((*inner).clone(), true),
            other => (other, false),
        };
        match target {
            Type::Class(class) if is_type && name == "new" => Some(Type::Class(class)),
            Type::Class(class) => match self.world.member(class, &name) {
                Some(member) => self.member(span, member),
                // A child of that class could still have it.
                None => {
                    self.out.unsure.push((span, name));
                    None
                }
            },
            Type::Enum(id) if is_type => {
                self.add(span, Thing::EnumValue(id, name), false);
                Some(Type::Unknown)
            }
            _ => Some(Type::Unknown),
        }
    }
}
