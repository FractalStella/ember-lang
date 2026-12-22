//! Cuts a file into tokens. Never fails: what it can't read becomes a problem and is skipped.

use crate::source::{Problem, Span};

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// Any word, also the reserved ones.
    Word(String),
    Int(i64),
    Float(f64),
    /// `0.5s`
    Seconds(f64),
    /// `57deg`, in degrees as written
    Degrees(f64),
    Text(String),
    /// `$"...{value}..."`
    Filled(Vec<Piece>),
    /// `$HUD/Timer`, `$'My Door'`
    NodePath(String),
    /// `'...'`, only useful after `%`
    Quoted(String),
    /// Operators and brackets
    Sign(&'static str),
    End,
}

/// Part of a filled text.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Text(String),
    /// Where the value is in the file, and what comes after its `:`.
    Value {
        span: Span,
        format: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: Kind,
    pub span: Span,
    /// The first token on its line
    pub first: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Comment {
    /// With its slashes
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Debug, Default)]
pub struct Lexed {
    pub tokens: Vec<Token>,
    pub comments: Vec<Comment>,
    pub problems: Vec<Problem>,
}

/// Longest first, so `<<=` is not read as `<<` and `=`.
const SIGNS: &[&str] = &[
    "<<=", ">>=", "==", "!=", "<=", ">=", "&&", "||", "<<", ">>", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "=>", "??",
    "?.", "{", "}", "(", ")", "[", "]", ";", ",", ".", ":", "?", "=", "+", "-", "*", "/", "%", "<", ">", "!", "~", "&", "|", "^",
];

pub fn is_name_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

pub fn is_name_part(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

pub fn lex(source: &str) -> Lexed {
    lex_part(source, Span::new(0, source.len()))
}

/// Reads only a part of the file, with positions still counted from the start of the file.
pub fn lex_part(source: &str, part: Span) -> Lexed {
    let end = part.end as usize;
    let mut lexer = Lexer { source: &source[..end], at: part.start as usize, first: true, out: Lexed::default() };
    if lexer.at == 0 && lexer.rest().starts_with('\u{feff}') {
        lexer.at = '\u{feff}'.len_utf8();
    }
    while lexer.next() {}
    let (span, first) = (Span::new(end, end), true);
    lexer.out.tokens.push(Token { kind: Kind::End, span, first });
    lexer.out
}

struct Lexer<'a> {
    source: &'a str,
    at: usize,
    first: bool,
    out: Lexed,
}

impl Lexer<'_> {
    fn rest(&self) -> &str {
        &self.source[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn problem(&mut self, start: usize, message: impl Into<String>) {
        self.out.problems.push(Problem::error(Span::new(start, self.at), message));
    }

    fn push(&mut self, start: usize, kind: Kind) {
        self.out.tokens.push(Token { kind, span: Span::new(start, self.at), first: self.first });
        self.first = false;
    }

    /// Moves on while the letters fit, and gives what was read.
    fn take(&mut self, fits: impl Fn(char) -> bool) -> String {
        let rest = self.rest();
        let length = rest.find(|c| !fits(c)).unwrap_or(rest.len());
        let text = rest[..length].to_string();
        self.at += length;
        text
    }

    fn next(&mut self) -> bool {
        let start = self.at;
        let Some(c) = self.peek() else { return false };
        if c == '\n' {
            self.at += 1;
            self.first = true;
        } else if c.is_whitespace() {
            self.at += c.len_utf8();
        } else if self.rest().starts_with("//") || c == '#' {
            // `#region` and `#endregion` only fold code in the editor.
            let text = self.take(|c| c != '\n').trim_end().to_string();
            if c == '#' && !text.starts_with("#region") && !text.starts_with("#endregion") {
                self.problem(start, "a comment starts with //");
            }
            self.out.comments.push(Comment { text, span: Span::new(start, self.at) });
        } else if self.rest().starts_with("/*") {
            let length = self.rest().find("*/");
            self.first |= self.rest()[..length.unwrap_or(self.rest().len())].contains('\n');
            self.at = length.map_or(self.source.len(), |l| start + l + 2);
            if length.is_none() {
                self.problem(start, "this comment never ends: add */");
            }
            self.out.comments.push(Comment { text: self.source[start..self.at].to_string(), span: Span::new(start, self.at) });
        } else if is_name_start(c) {
            let word = self.take(is_name_part);
            self.push(start, Kind::Word(word));
        } else if c.is_ascii_digit() {
            self.number(start);
        } else if c == '"' {
            let kind = self.text(start);
            self.push(start, kind);
        } else if self.rest().starts_with("$\"") {
            self.at += 1;
            let kind = self.filled(start);
            self.push(start, kind);
        } else if c == '$' {
            self.at += 1;
            let path = if self.peek() == Some('\'') { self.quoted(start) } else { self.path() };
            if path.is_empty() {
                self.problem(start, "$ needs the name of a node");
            }
            self.push(start, Kind::NodePath(path));
        } else if c == '\'' {
            let text = self.quoted(start);
            self.push(start, Kind::Quoted(text));
        } else if let Some(sign) = SIGNS.iter().find(|s| self.rest().starts_with(**s)) {
            self.at += sign.len();
            self.push(start, Kind::Sign(sign));
        } else {
            self.at += c.len_utf8();
            self.problem(start, format!("Ember doesn't use {c}"));
        }
        true
    }

    fn number(&mut self, start: usize) {
        for (prefix, base) in [("0x", 16), ("0X", 16), ("0b", 2), ("0B", 2)] {
            if self.rest().starts_with(prefix) {
                self.at += 2;
                let digits = self.take(|c| c.is_ascii_alphanumeric() || c == '_').replace('_', "");
                // Through u64: 0xFFFFFFFFFFFFFFFF is a mask, not a mistake.
                let value = u64::from_str_radix(&digits, base).unwrap_or_else(|_| {
                    self.problem(start, "this isn't a whole number");
                    0
                });
                return self.push(start, Kind::Int(value as i64));
            }
        }
        let digit = |c: char| c.is_ascii_digit() || c == '_';
        let mut text = self.take(digit);
        let mut whole = true;
        let follows = |rest: &str, at: usize| rest.chars().nth(at).is_some_and(|c| c.is_ascii_digit());
        if self.peek() == Some('.') && follows(self.rest(), 1) {
            self.at += 1;
            text = text + "." + &self.take(digit);
            whole = false;
        }
        let rest = self.rest();
        let signed = usize::from(rest.get(1..).unwrap_or("").starts_with(['+', '-']));
        if rest.starts_with(['e', 'E']) && follows(rest, 1 + signed) {
            text += &rest[..1 + signed];
            self.at += 1 + signed;
            text += &self.take(digit);
            whole = false;
        }
        let text = text.replace('_', "");
        let value: f64 = text.parse().unwrap_or(0.0);
        let unit = self.take(is_name_part);
        let kind = match unit.as_str() {
            "" if whole => Kind::Int(text.parse().unwrap_or_else(|_| {
                self.problem(start, "this number is too big");
                0
            })),
            "" => Kind::Float(value),
            "s" => Kind::Seconds(value),
            "deg" => Kind::Degrees(value),
            _ => {
                let hint = if matches!(unit.as_str(), "f" | "F" | "d") {
                    format!("write {text} without {unit}")
                } else {
                    "a unit is s or deg".into()
                };
                self.problem(start, hint);
                Kind::Float(value)
            }
        };
        self.push(start, kind);
    }

    /// `HUD/Timer`, `../Door`: ends at the first thing that can't be part of a path.
    fn path(&mut self) -> String {
        let start = self.at;
        loop {
            if self.rest().starts_with("..") {
                self.at += 2;
            } else if self.peek().is_some_and(is_name_start) {
                self.take(is_name_part);
            }
            let after = self.rest().strip_prefix('/');
            if self.at == start || !after.is_some_and(|a| a.starts_with(is_name_start) || a.starts_with("..")) {
                return self.source[start..self.at].to_string();
            }
            self.at += 1;
        }
    }

    fn quoted(&mut self, start: usize) -> String {
        self.at += 1;
        let text = self.take(|c| c != '\'' && c != '\n');
        if self.peek() == Some('\'') {
            self.at += 1;
        } else {
            self.problem(start, "this name never ends: add '");
        }
        text
    }

    /// Reads the opening quotes and says how the text ends.
    fn quotes(&mut self) -> &'static str {
        let quotes = if self.rest().starts_with("\"\"\"") { "\"\"\"" } else { "\"" };
        self.at += quotes.len();
        quotes
    }

    fn text(&mut self, start: usize) -> Kind {
        let quotes = self.quotes();
        let mut text = String::new();
        while !self.text_ends(start, quotes) {
            text.push(self.letter());
        }
        Kind::Text(text)
    }

    fn text_ends(&mut self, start: usize, quotes: &str) -> bool {
        if self.rest().starts_with(quotes) {
            self.at += quotes.len();
            return true;
        }
        let unfinished = self.peek().is_none_or(|c| c == '\n' && quotes.len() == 1);
        if unfinished {
            self.problem(start, "this text never ends: add \"");
        }
        unfinished
    }

    /// One letter of a text, with `\n` and friends worked out.
    fn letter(&mut self) -> char {
        let start = self.at;
        let c = self.peek().unwrap_or('\0');
        self.at += c.len_utf8();
        if c != '\\' {
            return c;
        }
        let escaped = self.peek().unwrap_or('\0');
        if escaped == '\n' {
            return c;
        }
        self.at += escaped.len_utf8();
        match escaped {
            'n' => '\n',
            't' => '\t',
            'r' => '\r',
            '"' | '\\' | '\'' => escaped,
            'u' => {
                let digits: String = self.rest().chars().take(4).collect();
                match u32::from_str_radix(&digits, 16).ok().filter(|_| digits.len() == 4).and_then(char::from_u32) {
                    Some(letter) => {
                        self.at += 4;
                        letter
                    }
                    None => {
                        self.problem(start, "\\u needs four digits, like \\u00e9");
                        ' '
                    }
                }
            }
            _ => {
                self.problem(start, format!("\\{escaped} means nothing: write \\\\ for a real \\"));
                escaped
            }
        }
    }

    fn filled(&mut self, start: usize) -> Kind {
        let quotes = self.quotes();
        let mut pieces = Vec::new();
        let mut text = String::new();
        while !self.text_ends(start, quotes) {
            if self.rest().starts_with("{{") || self.rest().starts_with("}}") {
                text.push(self.peek().unwrap_or('{'));
                self.at += 2;
            } else if self.peek() == Some('{') {
                if !text.is_empty() {
                    pieces.push(Piece::Text(std::mem::take(&mut text)));
                }
                self.at += 1;
                let piece = self.value_in_text(quotes);
                pieces.push(piece);
            } else {
                text.push(self.letter());
            }
        }
        if !text.is_empty() {
            pieces.push(Piece::Text(text));
        }
        Kind::Filled(pieces)
    }

    /// The value between `{` and `}`. It can hold texts and brackets of its own.
    fn value_in_text(&mut self, quotes: &str) -> Piece {
        let start = self.at;
        let mut depth = 0;
        let mut format_at = None;
        loop {
            let Some(c) = self.peek().filter(|c| *c != '\n' || quotes.len() > 1) else {
                self.problem(start, "this value never ends: add }");
                break;
            };
            match c {
                '"' => {
                    let inner = self.at;
                    self.text(inner);
                    continue;
                }
                '(' | '[' | '{' => depth += 1,
                '}' if depth == 0 => break,
                ')' | ']' | '}' => depth -= 1,
                ':' if depth == 0 && format_at.is_none() => format_at = Some(self.at),
                _ => {}
            }
            self.at += c.len_utf8();
        }
        let end = self.at;
        self.at += usize::from(self.peek() == Some('}'));
        let format = format_at.map(|f| self.source[f + 1..end].to_string());
        Piece::Value { span: Span::new(start, format_at.unwrap_or(end)), format }
    }
}
