//! Places as editors count them: lines from 0, and columns in the halves of UTF-16.

use super::json::Json;
use crate::source::{Lines, Span};
use std::cell::Cell;

pub struct Positions<'a> {
    text: &'a str,
    lines: Lines,
    /// The last place that was asked for, and its column. The next one is often behind it on the same line, and lines can be long.
    last: Cell<(u32, u32)>,
}

impl<'a> Positions<'a> {
    pub fn of(text: &'a str) -> Positions<'a> {
        Positions { text, lines: Lines::of(text), last: Cell::new((0, 0)) }
    }

    pub fn position(&self, at: u32) -> Json {
        let line = self.lines.line(at);
        let start = self.lines.start(line).unwrap_or(0);
        let (from, before) = Some(self.last.get()).filter(|(last, _)| start <= *last && *last <= at).unwrap_or((start, 0));
        let column = before + Span { start: from, end: at }.text(self.text).encode_utf16().count() as u32;
        self.last.set((at, column));
        Json::object([("line", (line - 1).into()), ("character", column.into())])
    }

    pub fn range(&self, span: Span) -> Json {
        Json::object([("start", self.position(span.start)), ("end", self.position(span.end))])
    }

    /// The place in the text. What lies past the end of a line or the file becomes that end.
    pub fn at(&self, position: &Json) -> u32 {
        let (line, column) = (position.get("line").number().unwrap_or(0), position.get("character").number().unwrap_or(0));
        let Some(start) = self.lines.start(line + 1) else { return self.text.len() as u32 };
        let rest = &self.text[start as usize..];
        let mut left = column as usize;
        for (i, c) in rest.char_indices() {
            if left == 0 || c == '\n' || (c == '\r' && rest[i..].starts_with("\r\n")) {
                return start + i as u32;
            }
            left = left.saturating_sub(c.len_utf16());
        }
        self.text.len() as u32
    }

    pub fn span(&self, range: &Json) -> Span {
        let start = self.at(range.get("start"));
        Span { start, end: self.at(range.get("end")).max(start) }
    }
}
