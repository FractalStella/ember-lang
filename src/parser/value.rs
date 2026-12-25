//! Values: everything that can stand on the right of a `=`.

use super::{GAME_WORDS, Limits, Parser};
use crate::ast::*;
use crate::lexer::{self, Kind, Piece};
use crate::source::Span;

/// Weakest first. Comparisons sit between `not` and these.
const LEVELS: &[&[(&str, Operator)]] = &[
    &[("|", Operator::BitOr)],
    &[("^", Operator::BitXor)],
    &[("&", Operator::BitAnd)],
    &[("<<", Operator::ShiftLeft), (">>", Operator::ShiftRight)],
    &[("+", Operator::Add), ("-", Operator::Subtract)],
    &[("*", Operator::Multiply), ("/", Operator::Divide), ("%", Operator::Remainder)],
];

const COMPARISONS: &[(&str, Operator)] = &[
    ("==", Operator::Equal),
    ("!=", Operator::NotEqual),
    ("<", Operator::Less),
    ("<=", Operator::LessEqual),
    (">", Operator::Greater),
    (">=", Operator::GreaterEqual),
];

impl Parser<'_> {
    fn make(&mut self, start: Span, kind: ValueKind) -> Value {
        Value { id: self.id(), kind, span: self.since(start) }
    }

    fn missing(&mut self) -> Value {
        let end = self.before().end;
        let span = if self.token(0).first || self.at_end() { Span { start: end.saturating_sub(1), end } } else { self.here() };
        self.error(span, "a value is missing here");
        Value { id: self.id(), kind: ValueKind::Missing, span }
    }

    /// A value inside brackets, where nothing outside limits it.
    fn free_value(&mut self) -> Value {
        self.with_limits(Limits::default(), Self::value)
    }

    pub(super) fn with_limits<T>(&mut self, limits: Limits, read: impl FnOnce(&mut Self) -> T) -> T {
        let before = std::mem::replace(&mut self.limits, limits);
        let result = read(self);
        self.limits = before;
        result
    }

    pub(super) fn value(&mut self) -> Value {
        let start = self.here();
        let condition = self.fallback();
        if !self.eat("?") {
            return condition;
        }
        let yes = self.branch();
        self.expect(":");
        let no = self.branch();
        self.make(start, ValueKind::Choice { condition: Box::new(condition), yes: Box::new(yes), no: Box::new(no) })
    }

    fn branch(&mut self) -> Value {
        let value = self.value();
        if matches!(value.kind, ValueKind::Choice { .. }) {
            self.error(value.span, "one ? : inside another needs brackets");
        }
        value
    }

    fn fallback(&mut self) -> Value {
        let start = self.here();
        let value = self.or();
        if !self.eat("??") {
            return value;
        }
        let otherwise = self.fallback();
        self.make(start, ValueKind::Fallback { value: Box::new(value), otherwise: Box::new(otherwise) })
    }

    fn binary(&mut self, start: Span, operator: Operator, left: Value, right: Value) -> Value {
        self.make(start, ValueKind::Binary { operator, left: Box::new(left), right: Box::new(right) })
    }

    fn or(&mut self) -> Value {
        let start = self.here();
        let mut left = self.and();
        while self.eat_word("or") || self.eat("||") {
            let right = self.and();
            left = self.binary(start, Operator::Or, left, right);
        }
        left
    }

    fn and(&mut self) -> Value {
        let start = self.here();
        let mut left = self.not();
        while self.eat_word("and") || self.eat("&&") {
            let right = self.not();
            left = self.binary(start, Operator::And, left, right);
        }
        left
    }

    fn not(&mut self) -> Value {
        let start = self.here();
        if self.eat_word("not") || self.eat("!") {
            let value = Box::new(self.not());
            return self.make(start, ValueKind::Prefix { operator: Operator::Not, value });
        }
        let value = self.compare();
        if self.comparison().is_some() {
            self.error(self.here(), "compare two things at a time: a < b and b < c");
            self.next();
            self.bits(0);
        }
        value
    }

    fn comparison(&self) -> Option<Operator> {
        COMPARISONS.iter().find(|(sign, _)| self.is_sign(sign)).map(|(_, operator)| *operator)
    }

    fn compare(&mut self) -> Value {
        let start = self.here();
        let left = self.bits(0);
        if let Some(operator) = self.comparison() {
            self.next();
            let right = self.bits(0);
            return self.binary(start, operator, left, right);
        }
        let not_in = self.is_word("not") && self.word_at(1) == Some("in");
        if not_in || (self.is_word("in") && !self.limits.no_in) {
            self.at += if not_in { 2 } else { 1 };
            let list = Box::new(self.bits(0));
            return self.make(start, ValueKind::In { not: not_in, item: Box::new(left), list });
        }
        let mut left = left;
        loop {
            if self.eat_word("is") {
                let not = self.eat_word("not");
                let ty = self.short_type();
                left = self.make(start, ValueKind::Is { value: Box::new(left), not, ty });
            } else if self.eat_word("as") {
                let ty = self.short_type();
                left = self.make(start, ValueKind::As { value: Box::new(left), ty });
            } else {
                return left;
            }
        }
    }

    /// After `is` and `as`, a `?` belongs to a choice and not to the type.
    fn short_type(&mut self) -> TypeRef {
        self.try_type().unwrap_or_else(|| {
            let span = self.here();
            self.error(span, "a type is missing here");
            TypeRef { kind: TypeKind::Missing, span }
        })
    }

    pub(super) fn bits(&mut self, level: usize) -> Value {
        let start = self.here();
        let Some(operators) = LEVELS.get(level) else { return self.prefix() };
        let mut left = self.bits(level + 1);
        let mut count = 0;
        while let Some((_, operator)) = operators.iter().find(|(sign, _)| self.is_sign(sign)) {
            self.next();
            let right = self.bits(level + 1);
            left = self.binary(start, *operator, left, right);
            count += 1;
            if count == LONGEST {
                self.give_up();
            }
        }
        left
    }

    fn prefix(&mut self) -> Value {
        self.nested(Self::any_prefix)
    }

    fn any_prefix(&mut self) -> Value {
        let start = self.here();
        if self.eat_word("await") {
            if self.is_word("tween") && !self.sign_at(1, ".") && !self.sign_at(1, "(") {
                self.next();
                let tween = Box::new(self.tween());
                return self.make(start, ValueKind::AwaitTween(tween));
            }
            let value = Box::new(self.prefix());
            return self.make(start, ValueKind::Await(value));
        }
        for (sign, operator) in [("-", Operator::Negative), ("~", Operator::BitNot)] {
            if self.eat(sign) {
                let value = Box::new(self.prefix());
                return self.make(start, ValueKind::Prefix { operator, value });
            }
        }
        if self.eat("+") {
            return self.prefix();
        }
        self.postfix()
    }

    /// After the word `tween`.
    pub(super) fn tween(&mut self) -> Tween {
        let limits = Limits { no_in: true, ..self.limits };
        let target = self.with_limits(limits, Self::postfix);
        self.expect_word("to");
        let to = self.with_limits(limits, Self::value);
        self.expect_word("in");
        let time = self.time("in");
        let with = self.eat_word("with").then(|| self.name("with"));
        Tween { target, to, time, with }
    }

    /// The time after `after`, `every`, `cooldown` and `in`: a number with a unit, a name or something in brackets.
    pub(super) fn time(&mut self, word: &str) -> Value {
        let start = self.here();
        match self.token(0).kind {
            Kind::Seconds(_) => self.basic(),
            Kind::Int(_) | Kind::Float(_) | Kind::Degrees(_) => {
                let value = self.basic();
                let number = value.span.text(self.source).trim_end_matches("deg").to_string();
                self.error(value.span, format!("write {number}s"));
                value
            }
            Kind::Sign("(") => self.basic(),
            Kind::Word(_) if self.name_at(0) || self.is_word("this") => {
                let mut value = self.basic();
                while self.is_sign(".") && self.word_at(1).is_some() {
                    self.next();
                    let name = self.member_name();
                    value = self.make(start, ValueKind::Member { target: Box::new(value), name, safe: false });
                }
                if self.is_sign("(") && !self.token(0).first {
                    let called = value.span.text(self.source).to_string();
                    self.arguments();
                    let span = Span { start: start.start, end: self.before().end };
                    self.error(span, format!("put the time in brackets: {word} ({called}(...))"));
                    return Value { id: self.id(), kind: ValueKind::Missing, span };
                }
                value
            }
            _ => {
                self.error(start, format!("{word} needs a time, like 0.5s"));
                Value { id: self.id(), kind: ValueKind::Missing, span: start }
            }
        }
    }

    /// After a dot, any word is a name.
    pub(super) fn member_name(&mut self) -> Name {
        let span = self.here();
        // `player.` at the end of a line: what comes next is another statement, unless it's written further in.
        if let Some(word) = self.word_at(0).filter(|w| !self.token(0).first || (self.is_further_in() && !RESERVED_STARTS.contains(w))) {
            let text = word.to_string();
            self.next();
            return Name { text, span };
        }
        let dot = self.before();
        self.error(dot, "a name is missing after the dot");
        Name { text: String::new(), span: Span { start: dot.end, end: dot.end } }
    }

    /// Whether this line starts further to the right than the one before it, as the rest of a long line does.
    fn is_further_in(&self) -> bool {
        let indent = |at: u32| {
            let line = &self.source[self.source[..at as usize].rfind('\n').map_or(0, |i| i + 1)..];
            line.len() - line.trim_start_matches([' ', '\t']).len()
        };
        indent(self.here().start) > indent(self.before().start)
    }

    pub(super) fn postfix(&mut self) -> Value {
        let start = self.here();
        let mut value = self.basic();
        for count in 0.. {
            if count == LONGEST {
                self.give_up();
            }
            if self.is_sign(".") || self.is_sign("?.") {
                let safe = self.is_sign("?.");
                self.next();
                let name = self.member_name();
                value = self.make(start, ValueKind::Member { target: Box::new(value), name, safe });
            } else if self.is_sign("(") {
                let arguments = self.arguments();
                value = self.make(start, ValueKind::Call { function: Box::new(value), arguments });
            } else if self.is_sign("[") {
                self.next();
                let index = self.free_value();
                self.expect("]");
                value = self.make(start, ValueKind::Index { target: Box::new(value), index: Box::new(index) });
            } else {
                break;
            }
        }
        value
    }

    pub(super) fn arguments(&mut self) -> Vec<Argument> {
        self.expect("(");
        self.with_limits(Limits::default(), |p| {
            p.list(")", |p| {
                let named = p.word_at(0).is_some() && p.sign_at(1, ":");
                let name = named.then(|| {
                    let name = p.member_name();
                    p.next();
                    name
                });
                Argument { name, value: p.value() }
            })
        })
    }

    fn basic(&mut self) -> Value {
        let start = self.here();
        if let Some(lambda) = self.lambda() {
            return lambda;
        }
        let kind = match self.token(0).kind.clone() {
            Kind::Int(n) => ValueKind::Int(n),
            Kind::Float(n) => ValueKind::Float(n),
            Kind::Seconds(n) => ValueKind::Seconds(n),
            Kind::Degrees(n) => ValueKind::Degrees(n),
            Kind::Text(text) => ValueKind::Text(text),
            Kind::NodePath(path) => ValueKind::Node { path, unique: false },
            Kind::Filled(pieces) => {
                self.next();
                let pieces = pieces.into_iter().map(|p| self.piece(p)).collect();
                return self.make(start, ValueKind::Filled(pieces));
            }
            Kind::Quoted(_) => {
                self.next();
                self.error(start, "text goes between \" and \"");
                return self.make(start, ValueKind::Missing);
            }
            Kind::Sign("%") => return self.unique_node(),
            Kind::Sign("(") => {
                self.next();
                let plain = self.word_at(0).filter(|w| matches!(*w, "int" | "float" | "bool" | "string")).map(str::to_string);
                if let Some(ty) = plain.filter(|_| self.sign_at(1, ")")) {
                    self.error(start, format!("write {ty}(...)"));
                    self.next();
                    self.next();
                    return self.postfix();
                }
                let value = Box::new(self.free_value());
                if self.is_sign(",") {
                    self.error(self.here(), "( ) holds one value: write Vector2(1, 2) or [1, 2]");
                    while self.eat(",") {
                        self.free_value();
                    }
                }
                self.expect(")");
                return self.make(start, ValueKind::Group(value));
            }
            Kind::Sign("[") => {
                self.next();
                let items = self.with_limits(Limits::default(), |p| p.list("]", Self::value));
                return self.make(start, ValueKind::List(items));
            }
            Kind::Sign("{") => {
                self.next();
                let pairs = self.with_limits(Limits::default(), |p| {
                    p.list("}", |p| {
                        let key = p.value();
                        p.expect(":");
                        (key, p.value())
                    })
                });
                return self.make(start, ValueKind::Dictionary(pairs));
            }
            Kind::Word(word) => return self.word_value(start, &word),
            Kind::Sign(_) | Kind::End => return self.missing(),
        };
        self.next();
        self.make(start, kind)
    }

    fn unique_node(&mut self) -> Value {
        let start = self.here();
        self.next();
        let path = match self.token(0).kind.clone() {
            Kind::Quoted(name) | Kind::Word(name) => {
                self.next();
                name
            }
            _ => {
                self.error(start, "% needs the name of a node");
                String::new()
            }
        };
        self.make(start, ValueKind::Node { path, unique: true })
    }

    fn piece(&mut self, piece: Piece) -> FilledPiece {
        let (span, format) = match piece {
            Piece::Text(text) => return FilledPiece::Text(text),
            Piece::Value { span, format } => (span, format),
        };
        let lexed = lexer::lex_part(self.source, span);
        self.problems.extend(lexed.problems);
        let (tokens, at) = (std::mem::replace(&mut self.tokens, lexed.tokens), std::mem::replace(&mut self.at, 0));
        let value = self.free_value();
        if !self.at_end() && value.span.end > value.span.start {
            self.error(self.here(), "only one value fits between { and }");
        }
        (self.tokens, self.at) = (tokens, at);
        FilledPiece::Value { value, format }
    }

    fn word_value(&mut self, start: Span, word: &str) -> Value {
        let kind = match word {
            "true" => ValueKind::Bool(true),
            "false" => ValueKind::Bool(false),
            "null" => ValueKind::Null,
            "this" => ValueKind::This,
            "base" => ValueKind::Base,
            "new" => return self.new_object(),
            "switch" => return self.switch_value(),
            "int" | "float" | "bool" | "string" => ValueKind::Name(word.to_string()),
            _ if self.name_at(0) => ValueKind::Name(word.to_string()),
            _ => return self.missing(),
        };
        self.next();
        self.make(start, kind)
    }

    fn new_object(&mut self) -> Value {
        let start = self.here();
        self.next();
        let ty = self.short_type();
        let arguments = if self.is_sign("(") { self.arguments() } else { Vec::new() };
        let filled = self.is_sign("{") && (self.sign_at(1, "}") || (self.word_at(1).is_some() && self.sign_at(2, "=")));
        let fields = if filled {
            self.next();
            self.with_limits(Limits::default(), |p| {
                p.list("}", |p| {
                    let name = p.name("a field");
                    p.expect("=");
                    (name, p.value())
                })
            })
        } else {
            Vec::new()
        };
        self.make(start, ValueKind::New { ty, arguments, fields })
    }

    fn switch_value(&mut self) -> Value {
        let start = self.here();
        self.next();
        self.expect("(");
        let value = Box::new(self.free_value());
        self.expect(")");
        self.expect("{");
        let arms = self.list("}", |p| {
            let patterns = p.patterns();
            (patterns, p.free_value())
        });
        self.make(start, ValueKind::Switch { value, arms })
    }

    /// `Kind.Food, Kind.Potion =>` or `default =>`
    pub(super) fn patterns(&mut self) -> Vec<Value> {
        let mut out = Vec::new();
        if !self.eat_word("default") {
            let limits = Limits { no_lambda: true, ..Limits::default() };
            loop {
                out.push(self.with_limits(limits, |p| p.bits(0)));
                if !self.eat(",") {
                    break;
                }
            }
        }
        self.expect("=>");
        out
    }

    /// `x => ...`, `(a, b) => ...` or, for a function that takes anything, `(int a, string b) => ...`
    fn lambda(&mut self) -> Option<Value> {
        let start = self.here();
        if self.limits.no_lambda || !(self.name_at(0) || self.is_sign("(")) {
            return None;
        }
        let names = self.attempt(|p| {
            let mut names = Vec::new();
            if p.name_at(0) {
                names.push((None, p.name("a parameter")));
            } else {
                p.next();
                while p.word_at(0).is_some() {
                    let is_name = p.name_at(0) && (p.sign_at(1, ",") || p.sign_at(1, ")"));
                    let ty = if is_name { None } else { Some(p.try_type()?) };
                    if !p.name_at(0) {
                        return None;
                    }
                    names.push((ty, p.name("a parameter")));
                    if !p.eat(",") {
                        break;
                    }
                }
                p.eat(")").then_some(())?;
            }
            p.eat("=>").then_some(names)
        })?;
        let (types, names): (Vec<_>, Vec<_>) = names.into_iter().unzip();
        let parameters = names.into_iter().map(|n| (self.id(), n)).collect();
        let body = if self.is_sign("{") {
            Body::Block(self.with_limits(Limits::default(), Self::block))
        } else {
            Body::Line(Box::new(self.one_line()))
        };
        Some(self.make(start, ValueKind::Lambda { parameters, types, body: Box::new(body) }))
    }
}

/// The most parts one calculation, or one chain of `.` and `( )`, can have.
const LONGEST: usize = 1000;

/// Words that start a statement: after `player.` and a new line they are not a member's name.
const RESERVED_STARTS: &[&str] =
    &["if", "for", "while", "return", "break", "continue", "switch", "var", "int", "float", "bool", "string", "void", "const", "await"];

/// Whether a game word at the start of a statement is just a name, by what follows it.
pub(super) fn makes_it_a_name(sign: &Kind) -> bool {
    matches!(sign, Kind::Sign("=" | "." | "[" | "++" | "--" | "?." | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>="))
}

pub(super) fn is_game_word(word: &str) -> bool {
    GAME_WORDS.contains(&word)
}
