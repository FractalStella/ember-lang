//! Turns tokens into a tree. Half-written code gives a tree with `Missing` parts and problems, never a failure.

mod file;
mod statement;
mod value;

use crate::ast::{File, Id, Name, TypeKind, TypeRef};
use crate::lexer::{self, Comment, Kind, Token};
use crate::source::{Problem, Span};

/// How the problem of a missing sign, value or type ends.
pub const MISSING: &str = " is missing here";

/// Words that can't be a name.
pub const RESERVED: &[&str] = &[
    "abstract",
    "and",
    "as",
    "await",
    "base",
    "bool",
    "break",
    "case",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "else",
    "enum",
    "false",
    "float",
    "for",
    "if",
    "in",
    "int",
    "interface",
    "is",
    "late",
    "namespace",
    "new",
    "not",
    "null",
    "or",
    "override",
    "private",
    "protected",
    "readonly",
    "return",
    "signal",
    "static",
    "string",
    "switch",
    "this",
    "true",
    "using",
    "var",
    "void",
    "while",
];

/// Words with a meaning only where a statement or member starts.
pub const GAME_WORDS: &[&str] =
    &["after", "check", "cooldown", "enter", "every", "exit", "get", "go", "set", "stays", "state", "to", "tween", "when", "with"];

#[derive(Clone)]
pub struct Parsed {
    pub file: File,
    pub comments: Vec<Comment>,
    pub problems: Vec<Problem>,
}

pub fn parse(source: &str) -> Parsed {
    let lexed = lexer::lex(source);
    let mut parser = Parser {
        source,
        tokens: lexed.tokens,
        at: 0,
        ids: 0,
        comments: lexed.comments,
        problems: lexed.problems,
        limits: Limits::default(),
        depth: 0,
    };
    let mut file = parser.file();
    file.ids = parser.ids;
    parser.problems.sort_by_key(|p| p.span.start);
    Parsed { file, comments: parser.comments, problems: parser.problems }
}

/// What a value can't contain where it stands.
#[derive(Clone, Copy, Default)]
struct Limits {
    /// In `tween x to VALUE in 1s`
    no_in: bool,
    /// In a `switch`, `Idle => run();` is an arm and not a small function
    no_lambda: bool,
}

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token>,
    at: usize,
    ids: Id,
    comments: Vec<Comment>,
    problems: Vec<Problem>,
    limits: Limits,
    /// How many statements and values are around this one.
    depth: usize,
}

impl Parser<'_> {
    fn id(&mut self) -> Id {
        self.ids += 1;
        self.ids - 1
    }

    fn token(&self, ahead: usize) -> &Token {
        &self.tokens[(self.at + ahead).min(self.tokens.len() - 1)]
    }

    fn here(&self) -> Span {
        self.token(0).span
    }

    /// The place of the token before this one.
    fn before(&self) -> Span {
        self.tokens[self.at.saturating_sub(1)].span
    }

    fn since(&self, start: Span) -> Span {
        start.to(self.before())
    }

    fn at_end(&self) -> bool {
        self.token(0).kind == Kind::End
    }

    fn next(&mut self) {
        self.at = (self.at + 1).min(self.tokens.len() - 1);
    }

    fn sign_at(&self, ahead: usize, sign: &str) -> bool {
        matches!(&self.token(ahead).kind, Kind::Sign(s) if *s == sign)
    }

    fn word_at(&self, ahead: usize) -> Option<&str> {
        match &self.token(ahead).kind {
            Kind::Word(word) => Some(word),
            _ => None,
        }
    }

    fn is_sign(&self, sign: &str) -> bool {
        self.sign_at(0, sign)
    }

    fn is_word(&self, word: &str) -> bool {
        self.word_at(0) == Some(word)
    }

    /// A word that isn't reserved.
    fn name_at(&self, ahead: usize) -> bool {
        self.word_at(ahead).is_some_and(|w| !RESERVED.contains(&w))
    }

    fn eat(&mut self, sign: &str) -> bool {
        let found = self.is_sign(sign);
        if found {
            self.next();
        }
        found
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let found = self.is_word(word);
        if found {
            self.next();
        }
        found
    }

    fn error(&mut self, span: Span, message: impl Into<String>) {
        // One problem per place: the first one is the cause, the others follow from it.
        if self.problems.last().is_none_or(|p| p.span.start != span.start) {
            self.problems.push(Problem::error(span, message));
        }
    }

    /// Eats a sign that has to be there. When it isn't, the problem goes right after what was written.
    fn expect(&mut self, sign: &str) -> bool {
        let found = self.eat(sign);
        if !found {
            let end = self.before().end;
            self.error(Span { start: end.saturating_sub(1), end }, format!("{sign}{MISSING}"));
        }
        found
    }

    fn expect_word(&mut self, word: &str) -> bool {
        let found = self.eat_word(word);
        if !found {
            self.error(self.here(), format!("write {word} here"));
        }
        found
    }

    fn name(&mut self, what: &str) -> Name {
        let span = self.here();
        if self.name_at(0) {
            let text = self.word_at(0).unwrap_or_default().to_string();
            self.next();
            return Name { text, span };
        }
        let message = match self.word_at(0) {
            Some(word) => format!("{word} can't be a name, Ember uses it"),
            None => format!("{what} needs a name"),
        };
        self.error(span, message);
        if self.word_at(0).is_some() && !self.token(0).first {
            self.next();
        }
        Name { text: String::new(), span }
    }

    /// Reads something that can have the same kind of thing inside it.
    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> T) -> T {
        const DEEPEST: usize = 150;
        self.depth += 1;
        if self.depth == DEEPEST {
            self.give_up();
        }
        let result = read(self);
        self.depth -= 1;
        result
    }

    /// Leaves the rest unread: the compiler goes through the tree level by level, and would run out of memory for that.
    fn give_up(&mut self) {
        self.error(self.here(), "this goes too deep: split it up");
        self.at = self.tokens.len() - 1;
    }

    /// Runs `read`, and goes back to where it started when that gives nothing.
    fn attempt<T>(&mut self, read: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let (at, ids, problems) = (self.at, self.ids, self.problems.len());
        let result = read(self);
        if result.is_none() {
            (self.at, self.ids) = (at, ids);
            self.problems.truncate(problems);
        }
        result
    }

    /// Reads `read` again and again until the closing sign, with commas between.
    fn list<T>(&mut self, close: &str, mut read: impl FnMut(&mut Self) -> T) -> Vec<T> {
        let mut out = Vec::new();
        while !self.is_sign(close) && !self.at_end() {
            let at = self.at;
            out.push(read(self));
            if !self.eat(",") {
                break;
            }
            if self.at == at {
                break;
            }
        }
        self.expect(close);
        out
    }

    /// The type at this place, or nothing (and nothing eaten) when it isn't one.
    fn try_type(&mut self) -> Option<TypeRef> {
        let start = self.here();
        let word = self.word_at(0)?;
        let kind = if matches!(word, "int" | "float" | "bool" | "string") {
            let name = Name { text: word.to_string(), span: start };
            self.next();
            TypeKind::Path(vec![name], Vec::new())
        } else if self.name_at(0) {
            let mut path = vec![self.name("a type")];
            while self.is_sign(".") && self.name_at(1) {
                self.next();
                path.push(self.name("a type"));
            }
            let arguments = if self.is_sign("<") { self.type_arguments().unwrap_or_default() } else { Vec::new() };
            TypeKind::Path(path, arguments)
        } else {
            return None;
        };
        let mut ty = TypeRef { kind, span: self.since(start) };
        while self.is_sign("[") && self.sign_at(1, "]") {
            self.next();
            self.next();
            ty = TypeRef { kind: TypeKind::List(Box::new(ty)), span: self.since(start) };
        }
        Some(ty)
    }

    fn type_arguments(&mut self) -> Option<Vec<TypeRef>> {
        self.attempt(|p| {
            p.next();
            let mut out = Vec::new();
            loop {
                out.push(p.try_full_type()?);
                if !p.eat(",") {
                    break;
                }
            }
            if p.is_sign(">>") {
                // `Dictionary<string, Func<int>>`: two brackets that were read as one sign.
                let span = p.here();
                p.tokens[p.at] = Token { kind: Kind::Sign(">"), span: Span { start: span.start + 1, end: span.end }, first: false };
                return Some(out);
            }
            p.eat(">").then_some(out)
        })
    }

    /// A type with any `?` and `[]` behind it.
    fn try_full_type(&mut self) -> Option<TypeRef> {
        let start = self.here();
        let mut ty = self.try_type()?;
        loop {
            if self.eat("?") {
                ty = TypeRef { kind: TypeKind::Nullable(Box::new(ty)), span: self.since(start) };
            } else if self.is_sign("[") && self.sign_at(1, "]") {
                self.next();
                self.next();
                ty = TypeRef { kind: TypeKind::List(Box::new(ty)), span: self.since(start) };
            } else {
                return Some(ty);
            }
        }
    }

    fn ty(&mut self) -> TypeRef {
        self.try_full_type().unwrap_or_else(|| {
            let span = self.here();
            self.error(span, "a type is missing here");
            TypeRef { kind: TypeKind::Missing, span }
        })
    }
}
