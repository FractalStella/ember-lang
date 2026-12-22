//! Writes Godot's compiled script format (`.gdc`), with an Ember line number on every token.
//!
//! The code maker writes GDScript as text, because that is easy to read and test. This turns it into the tokens Godot's
//! own compiler would make of it. Two marks in the text say what GDScript can't:
//! - `LINE 12 LINE`: from here on, this comes from line 12 of the Ember file
//! - `NAME`: the next word is a name, also when GDScript uses it: an Ember variable may be called `match`

/// `GDScriptTokenizerBuffer::TOKENIZER_VERSION`, for Godot 4.5 to 4.8. Another version can't read what this writes.
pub const VERSION: u32 = 101;
pub const LINE: char = '\u{1}';
pub const NAME: char = '\u{2}';
/// Added to the number of a line that isn't the user's: the debugger passes over it (`EMBER_QUIET_LINE` in the engine).
pub const QUIET: u32 = 1 << 30;

/// In the order of `GDScriptTokenizer::Token::Type`.
const KINDS: &[&str] = &[
    "EMPTY",
    "ANNOTATION",
    "IDENTIFIER",
    "LITERAL",
    "<",
    "<=",
    ">",
    ">=",
    "==",
    "!=",
    "and",
    "or",
    "not",
    "&&",
    "||",
    "!",
    "&",
    "|",
    "~",
    "^",
    "<<",
    ">>",
    "+",
    "-",
    "*",
    "**",
    "/",
    "%",
    "=",
    "+=",
    "-=",
    "*=",
    "**=",
    "/=",
    "%=",
    "<<=",
    ">>=",
    "&=",
    "|=",
    "^=",
    "if",
    "elif",
    "else",
    "for",
    "while",
    "break",
    "continue",
    "pass",
    "return",
    "match",
    "when",
    "as",
    "assert",
    "await",
    "breakpoint",
    "class",
    "class_name",
    "const",
    "enum",
    "extends",
    "func",
    "in",
    "is",
    "namespace",
    "preload",
    "self",
    "signal",
    "static",
    "super",
    "trait",
    "var",
    "void",
    "yield",
    "[",
    "]",
    "{",
    "}",
    "(",
    ")",
    ",",
    ";",
    ".",
    "..",
    "...",
    ":",
    "$",
    "->",
    "_",
    "NEWLINE",
    "INDENT",
    "DEDENT",
    "PI",
    "TAU",
    "INF",
    "NAN",
];
const ANNOTATION: u32 = 1;
const IDENTIFIER: u32 = 2;
const LITERAL: u32 = 3;

/// Every fourth column is one deeper, as Godot counts a tab.
const TAB: u32 = 4;

/// Whether GDScript uses a word itself.
pub fn is_keyword(word: &str) -> bool {
    kind_of(word).is_some() || matches!(word, "true" | "false" | "null")
}

fn kind_of(word: &str) -> Option<u32> {
    // The names in capitals are kinds, not words.
    let is_word = !matches!(word, "EMPTY" | "ANNOTATION" | "IDENTIFIER" | "LITERAL" | "NEWLINE" | "INDENT" | "DEDENT");
    KINDS.iter().position(|k| *k == word).filter(|_| is_word).map(|k| k as u32)
}

#[derive(Default)]
struct Writer {
    names: Vec<String>,
    /// Already as Godot stores them.
    constants: Vec<Vec<u8>>,
    /// Token index, Ember line and column of each line of code.
    lines: Vec<(u32, u32, u32)>,
    tokens: Vec<u8>,
    count: u32,
    line: u32,
}

/// `code` is GDScript, indented with tabs. Every line should start with its line mark.
pub fn compile(code: &str) -> Vec<u8> {
    let mut writer = Writer { line: 1, ..Writer::default() };
    for line in code.split('\n') {
        let depth = line.len() - line.trim_start_matches('\t').len();
        writer.line_of_code(&line[depth..], 1 + TAB * depth as u32);
    }
    writer.finish()
}

fn index_in<T: PartialEq>(table: &mut Vec<T>, item: T) -> u32 {
    let index = table.iter().position(|x| *x == item).unwrap_or_else(|| {
        table.push(item);
        table.len() - 1
    });
    index as u32
}

impl Writer {
    fn token(&mut self, kind: u32, index: Option<u32>) {
        match index {
            Some(index) => self.tokens.extend((kind | index << 8 | 0x80).to_le_bytes()),
            None => self.tokens.push(kind as u8),
        }
        self.tokens.extend(self.line.to_le_bytes());
        self.count += 1;
    }

    fn constant(&mut self, stored: Vec<u8>) {
        let index = index_in(&mut self.constants, stored);
        self.token(LITERAL, Some(index));
    }

    fn name(&mut self, kind: u32, name: &str) {
        let index = index_in(&mut self.names, name.to_string());
        self.token(kind, Some(index));
    }

    fn line_of_code(&mut self, code: &str, column: u32) {
        let mut rest = code;
        let mut started = false;
        while let Some(c) = rest.chars().next() {
            if c == ' ' || c == '\t' {
                rest = &rest[1..];
                continue;
            }
            if c == '#' {
                return;
            }
            if c == LINE {
                let end = rest[1..].find(LINE).map_or(rest.len(), |e| e + 1);
                self.line = rest[1..end].parse().unwrap_or(self.line);
                rest = &rest[(end + 1).min(rest.len())..];
                continue;
            }
            if !started {
                started = true;
                // The first line needs no entry: Godot starts with it.
                if self.count > 0 {
                    self.lines.push((self.count, self.line, column));
                }
            }
            rest = self.next(rest);
        }
    }

    /// Writes the first token of the text and gives what comes after it.
    fn next<'a>(&mut self, text: &'a str) -> &'a str {
        let word_end = |t: &str| t.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(t.len());
        let c = text.chars().next().unwrap_or(' ');
        if c == NAME || c == '@' {
            let end = 1 + word_end(&text[1..]);
            // An annotation keeps its @.
            if c == '@' {
                self.name(ANNOTATION, &text[..end])
            } else {
                self.name(IDENTIFIER, &text[1..end])
            }
            return &text[end..];
        }
        if c.is_ascii_digit() {
            let mut before = ' ';
            let ends = |x: char| {
                let goes_on = x.is_ascii_alphanumeric() || x == '.' || (matches!(x, '+' | '-') && before == 'e');
                before = x;
                !goes_on
            };
            let end = text.find(ends).unwrap_or(text.len());
            self.number(&text[..end]);
            return &text[end..];
        }
        if c == '"' || ((c == '&' || c == '^') && text[1..].starts_with('"')) {
            return self.text(text, c);
        }
        if c.is_alphabetic() || c == '_' {
            let end = word_end(text);
            match &text[..end] {
                "true" => self.constant([1u32.to_le_bytes(), 1u32.to_le_bytes()].concat()),
                "false" => self.constant([1u32.to_le_bytes(), 0u32.to_le_bytes()].concat()),
                "null" => self.constant(0u32.to_le_bytes().to_vec()),
                word => match kind_of(word) {
                    Some(kind) => self.token(kind, None),
                    None => self.name(IDENTIFIER, word),
                },
            }
            return &text[end..];
        }
        let longest = KINDS.iter().filter(|k| !k.starts_with(char::is_alphabetic) && text.starts_with(**k)).max_by_key(|k| k.len());
        let sign = longest.unwrap_or_else(|| panic!("the code maker wrote something GDScript doesn't know: {text}"));
        self.token(kind_of(sign).expect("it is in the list"), None);
        &text[sign.len()..]
    }

    fn number(&mut self, text: &str) {
        const WIDE: u32 = 1 << 16;
        let stored = match text.parse::<i64>() {
            Ok(n) => [(2 | WIDE).to_le_bytes().to_vec(), n.to_le_bytes().to_vec()],
            Err(_) => [(3 | WIDE).to_le_bytes().to_vec(), text.parse::<f64>().unwrap_or(0.0).to_le_bytes().to_vec()],
        };
        self.constant(stored.concat());
    }

    fn text<'a>(&mut self, text: &'a str, mark: char) -> &'a str {
        let start = if mark == '"' { 1 } else { 2 };
        let mut content = String::new();
        let mut letters = text[start..].char_indices();
        let mut end = text.len();
        while let Some((i, c)) = letters.next() {
            match c {
                '"' => {
                    end = start + i + 1;
                    break;
                }
                '\\' => match letters.next().map(|l| l.1) {
                    Some('n') => content.push('\n'),
                    Some('t') => content.push('\t'),
                    Some(other) => content.push(other),
                    None => {}
                },
                _ => content.push(c),
            }
        }
        // A Variant's type number: String or StringName.
        let kind: u32 = if mark == '&' { 21 } else { 4 };
        self.constant([kind.to_le_bytes().to_vec(), padded(&content)].concat());
        &text[end..]
    }

    fn finish(self) -> Vec<u8> {
        let mut out = b"GDSC".to_vec();
        let mut number = |n: u32| out.extend(n.to_le_bytes());
        number(VERSION);
        number(0); // not compressed
        [self.names.len() as u32, self.constants.len() as u32, self.lines.len() as u32, self.count].into_iter().for_each(&mut number);
        for name in &self.names {
            // Godot hides names a little.
            const MASK: u32 = 0xB6B6_B6B6;
            number(name.chars().count() as u32);
            name.chars().for_each(|c| number(c as u32 ^ MASK));
        }
        self.constants.iter().for_each(|c| out.extend(c));
        for (token, line, _) in &self.lines {
            out.extend([token.to_le_bytes(), line.to_le_bytes()].concat());
        }
        for (token, _, column) in &self.lines {
            out.extend([token.to_le_bytes(), column.to_le_bytes()].concat());
        }
        out.extend(self.tokens);
        out
    }
}

/// A text as Godot stores it: its length, then its bytes filled up to a multiple of four.
fn padded(text: &str) -> Vec<u8> {
    let mut out = (text.len() as u32).to_le_bytes().to_vec();
    out.extend(text.bytes());
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

/// A text as the maker writes it in its code.
pub fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            LINE | NAME => {}
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}
