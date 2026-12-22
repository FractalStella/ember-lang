//! Auto-format: indentation, spaces around operators and `} else {`. Only what stands between the words changes. Lines are
//! never split, and only an `else` moves up, to stand behind the `}` before it.

use super::colours::ends_value;
use super::{Edit, View};
use crate::ast::ValueKind;
use crate::lexer::{self, Kind, Token};
use crate::parser::RESERVED;
use crate::source::Span;
use std::collections::HashSet;

const STEP: &str = "    ";

/// Something written, a word or a comment.
struct Piece {
    span: Span,
    /// The number of the token, or `None` for a comment.
    token: Option<usize>,
}

/// An open bracket.
struct Open {
    sign: &'static str,
    /// How deep the line stands that it is on.
    outside: usize,
}

struct Formatter {
    tokens: Vec<Token>,
    /// Where each `?` and `:` of a choice is.
    choices: HashSet<u32>,
    open: Vec<Open>,
    /// How many `<` of types are open.
    types: usize,
    /// The tokens that close those.
    ends: HashSet<usize>,
    /// How deep the line that is being read stands.
    depth: usize,
    /// The first token of that line
    line: Option<usize>,
}

impl View<'_, '_> {
    /// The changes that tidy a file, or the lines of it that a selection touches.
    pub fn format(&self, file: usize, part: Option<Span>) -> Vec<Edit> {
        let source = self.source(file);
        let mut choices = HashSet::new();
        super::each_value(source, &mut |value| {
            if let ValueKind::Choice { condition, yes, no } = &value.kind {
                let find = |from: u32, to: u32, sign: char| {
                    let between = Span { start: from, end: to }.text(&source.text);
                    between.find(sign).map(|i| from + i as u32)
                };
                choices.extend(find(condition.span.end, yes.span.start, '?'));
                choices.extend(find(yes.span.end, no.span.start, ':'));
            }
        });
        let mut edits = format(&source.text, choices);
        if let Some(part) = part {
            let line = |at: u32| source.lines.line(at);
            edits.retain(|e| line(part.start) <= line(e.span.end) && line(e.span.end) <= line(part.end));
        }
        edits
    }
}

fn format(text: &str, choices: HashSet<u32>) -> Vec<Edit> {
    let lexed = lexer::lex(text);
    let mut tokens = lexed.tokens;
    tokens.retain(|t| t.kind != Kind::End);
    let mut pieces: Vec<Piece> = tokens.iter().enumerate().map(|(i, t)| Piece { span: t.span, token: Some(i) }).collect();
    pieces.extend(lexed.comments.iter().map(|c| Piece { span: Span { end: c.span.start + c.text.len() as u32, ..c.span }, token: None }));
    pieces.sort_by_key(|p| p.span.start);
    let mut formatter = Formatter { tokens, choices, open: Vec::new(), types: 0, ends: HashSet::new(), depth: 0, line: None };
    let mut edits = Vec::new();
    let mut end = if text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() as u32 } else { 0 };
    for (i, piece) in pieces.iter().enumerate() {
        let gap = Span { start: end, end: piece.span.start };
        let next = pieces[i..].iter().find_map(|p| p.token);
        let old = gap.text(text);
        let new = formatter.gap(i.checked_sub(1).map(|i| &pieces[i]), piece, next, old);
        // Letters that Ember doesn't know aren't pieces, but nobody wants to lose them.
        if new != old && old.trim().is_empty() {
            edits.push(Edit { span: gap, text: new });
        }
        if let Some(token) = piece.token {
            formatter.pass(token);
        }
        end = piece.span.end;
    }
    // One line end after the last line, and no spaces.
    let rest = Span { start: end, end: text.len() as u32 };
    let kept = line_ends(rest.text(text));
    let kept = if kept.is_empty() && !text[..end as usize].ends_with('\n') && !pieces.is_empty() { "\n".into() } else { kept };
    if kept != rest.text(text) && rest.text(text).trim().is_empty() {
        edits.push(Edit { span: rest, text: kept });
    }
    edits
}

fn line_ends(gap: &str) -> String {
    gap.chars().filter(|c| matches!(c, '\n' | '\r')).collect()
}

impl Formatter {
    fn sign(&self, token: Option<usize>) -> &str {
        match token.and_then(|i| self.tokens.get(i)).map(|t| &t.kind) {
            Some(Kind::Sign(sign)) => sign,
            _ => "",
        }
    }

    fn word(&self, token: Option<usize>) -> &str {
        match token.and_then(|i| self.tokens.get(i)).map(|t| &t.kind) {
            Some(Kind::Word(word)) => word,
            _ => "",
        }
    }

    /// What should stand between two pieces.
    fn gap(&mut self, before: Option<&Piece>, piece: &Piece, next: Option<usize>, old: &str) -> String {
        let Some(before) = before else {
            self.line = next;
            return line_ends(old);
        };
        if !old.contains('\n') {
            return match (before.token, piece.token) {
                (Some(a), Some(b)) => self.space(a, b, !old.is_empty()).to_string(),
                // Comments behind the code can be lined up.
                _ if old.is_empty() => " ".into(),
                _ => old.to_string(),
            };
        }
        // An `else` stands behind the `}` before it.
        if let (Some(a), Some(b)) = (before.token, piece.token)
            && self.sign(Some(a)) == "}"
            && self.word(Some(b)) == "else"
        {
            return " ".into();
        }
        let is_last_comment = piece.token.is_none() && matches!(self.sign(next), "}" | ")" | "]");
        self.depth = self.depth_of(next, is_last_comment);
        self.line = next;
        format!("{}{}", line_ends(old), STEP.repeat(self.depth))
    }

    /// How deep a line stands that starts with this token. `inside`: before the closing bracket, not on it.
    fn depth_of(&self, next: Option<usize>, inside: bool) -> usize {
        let base = self.open.last().map_or(0, |o| o.outside + 1);
        if matches!(self.sign(next), "}" | ")" | "]") {
            return if inside { base } else { self.open.last().map_or(0, |o| o.outside) };
        }
        base + usize::from(self.continues(next))
    }

    /// Whether a line goes on with what the one above it started.
    fn continues(&self, next: Option<usize>) -> bool {
        let Some(last) = next.unwrap_or(self.tokens.len()).checked_sub(1) else { return false };
        let starts_with_operator =
            matches!(self.sign(next), "." | "?." | "=>" | "??" | "?" | ":" | "+" | "*" | "/" | "&&" | "||" | "==" | "=")
                || matches!(self.word(next), "and" | "or");
        if starts_with_operator {
            return true;
        }
        if self.sign(next) == "{" {
            return false;
        }
        // The first word of the line above, whatever comments are between.
        let line = (0..=last).rev().find(|i| self.tokens[*i].first);
        let in_brackets = self.open.last().is_some_and(|o| o.sign != "{");
        match self.sign(Some(last)) {
            ";" | "{" | "}" | "(" | "[" => return false,
            "," => return self.open.is_empty(),
            "]" if self.sign(line) == "[" && !in_brackets => return false,
            _ => {}
        }
        let head = self.word(line);
        let is_head = matches!(head, "class" | "interface" | "namespace")
            || (matches!(head, "abstract" | "private") && matches!(self.word(line.map(|i| i + 1)), "class" | "interface" | "abstract"));
        !(is_head && self.sign(Some(last)) != ":")
    }

    /// Remembers the brackets.
    fn pass(&mut self, token: usize) {
        let Kind::Sign(sign) = self.tokens[token].kind else { return };
        match sign {
            "(" | "[" | "{" => self.open.push(Open { sign, outside: self.depth }),
            ")" | "]" | "}" => _ = self.open.pop(),
            "<" if self.starts_types(token) => self.types += 1,
            ">" | ">>" if self.types > 0 => {
                self.types = self.types.saturating_sub(sign.len());
                self.ends.insert(token);
            }
            _ => {}
        }
    }

    /// `Dictionary<`, not `a <`
    fn starts_types(&self, token: usize) -> bool {
        matches!(self.word(token.checked_sub(1)), "Dictionary" | "Func" | "Action" | "List" | "Array")
    }

    /// Whether a sign stands before its only value: `-1`, `!is_open`
    fn is_prefix(&self, token: usize) -> bool {
        match self.sign(Some(token)) {
            "!" | "~" => true,
            "-" | "+" => !ends_value(&self.tokens, token),
            "%" => !ends_value(&self.tokens, token),
            _ => false,
        }
    }

    /// What stands between two tokens of the same line.
    fn space(&self, a: usize, b: usize, had: bool) -> &'static str {
        const NONE: &str = "";
        const ONE: &str = " ";
        let (left, right) = (self.sign(Some(a)), self.sign(Some(b)));
        let word = self.word(Some(a));
        // `int[]>` and `Player?` end a type, `a > b` and `a ? b : c` don't.
        let ends_type = self.ends.contains(&a) || (left == "?" && !self.choices.contains(&self.tokens[a].span.start));
        let keep = if had { ONE } else { NONE };
        let is_choice = |i: usize| self.choices.contains(&self.tokens[i].span.start);
        // `- -a` isn't `--a`.
        let joined = format!("{left}{right}");
        if self.types == 0 && !left.is_empty() && lexer::SIGNS.iter().any(|s| s.len() > left.len() && joined.starts_with(s)) {
            return ONE;
        }
        match (left, right) {
            // `{ }` and `{}` are both fine.
            ("{", "}") | ("(", ")") | ("[", "]") => return if left == "{" { keep } else { NONE },
            ("(" | "[" | "." | "?.", _) | (_, ")" | "]" | "," | ";" | "." | "?." | "++" | "--") => return NONE,
            ("{", _) | (_, "}") | ("," | ";", _) => return ONE,
            _ => {}
        }
        if self.is_prefix(a) {
            return NONE;
        }
        if self.types > 0 || (right == "<" && self.starts_types(b)) {
            return match (left, right) {
                (_, "<" | ">" | ">>" | "?" | "[") | ("<", _) => NONE,
                _ => ONE,
            };
        }
        match right {
            "(" => {
                let is_word = matches!(word, "after" | "every" | "check" | "cooldown" | "to" | "with" | "when" | "stays");
                // `Tank.new()` calls it, whatever the word means elsewhere.
                let after_dot = matches!(self.sign(a.checked_sub(1)), "." | "?.");
                let calls = after_dot || matches!(word, "this" | "base" | "int" | "float" | "bool" | "string") || !RESERVED.contains(&word);
                return if (!word.is_empty() && calls && (after_dot || !is_word)) || matches!(left, ")" | "]") || ends_type {
                    NONE
                } else {
                    ONE
                };
            }
            "[" => {
                let is_tag = left == "]" && self.sign(self.line) == "[" && self.open.last().is_none_or(|o| o.sign == "{");
                let is_value =
                    !word.is_empty() && (!RESERVED.contains(&word) || matches!(word, "this" | "int" | "float" | "bool" | "string"));
                return if is_tag {
                    ONE
                } else if is_value
                    || matches!(left, ")" | "]")
                    || ends_type
                    || matches!(self.tokens[a].kind, Kind::Text(_) | Kind::NodePath(_))
                {
                    NONE
                } else {
                    ONE
                };
            }
            // `Player?`, `name: value`, `"a": 1`
            "?" => return if is_choice(b) { ONE } else { NONE },
            ":" => {
                let is_head = self.open.last().is_none_or(|o| o.sign == "{") && !self.in_dictionary(b);
                return if is_choice(b) || is_head { ONE } else { NONE };
            }
            _ => {}
        }
        ONE
    }

    /// Whether a `:` stands between the key and value of a dictionary, and not in the head of a class or constructor.
    fn in_dictionary(&self, colon: usize) -> bool {
        // A head has a class, or the brackets of a constructor, right before it on its line.
        let is_class = self.line.is_some_and(|line| (line..colon).any(|i| matches!(self.word(Some(i)), "class" | "interface")));
        let is_constructor = self.sign(colon.checked_sub(1)) == ")" && self.word(Some(colon + 1)) == "base";
        !self.open.is_empty() && !is_class && !is_constructor
    }
}
