//! The outline of a file: classes, regions, states, functions.

use super::View;
use super::hover::written_name;
use crate::ast::{Member, MemberKind, Name, Small};
use crate::source::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Class,
    Interface,
    Enum,
    Region,
    State,
    Function,
    Constructor,
    Field,
    Constant,
    Signal,
    When,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    /// All of it
    pub span: Span,
    /// Its name
    pub name_span: Span,
    pub inside: Vec<Entry>,
}

impl View<'_, '_> {
    pub fn outline(&self, file: usize) -> Vec<Entry> {
        let source = self.source(file);
        let tree = &source.parsed.file;
        let small = tree.small.iter().map(|s| match s {
            Small::Class(class) => Ok(class),
            Small::Enum(e) => Err(e),
        });
        let mut out = Vec::new();
        for item in tree.main.iter().map(Ok).chain(small) {
            out.push(match item {
                Ok(class) => {
                    let kind = if class.is_interface { Kind::Interface } else { Kind::Class };
                    let inside = self.regions(file, class.span, class.members.iter().filter_map(|m| self.entry(file, m)).collect());
                    Entry { inside, ..plain(&class.name, kind, class.span) }
                }
                Err(e) => plain(&e.name, Kind::Enum, e.name.span),
            });
        }
        out
    }

    fn entry(&self, file: usize, member: &Member) -> Option<Entry> {
        let text = &self.source(file).text;
        let kind = match &member.kind {
            MemberKind::Field(_) if member.modifiers.is_const => Kind::Constant,
            MemberKind::Field(_) => Kind::Field,
            MemberKind::Function(_) => Kind::Function,
            MemberKind::Constructor { .. } => Kind::Constructor,
            MemberKind::Signal { .. } => Kind::Signal,
            MemberKind::Enum(_) => Kind::Enum,
            MemberKind::State(state) => {
                let inside = state.members.iter().filter_map(|m| self.entry(file, m)).collect();
                return Some(Entry { inside, ..plain(&state.name, Kind::State, member.span) });
            }
            MemberKind::When(when) => {
                let name = Name { text: format!("when {}", when.source.span.text(text)), span: when.source.span };
                return Some(plain(&name, Kind::When, member.span));
            }
            MemberKind::Timed(statement) => {
                let head = member.span.text(text).lines().next().unwrap_or("");
                let head = head.split(['{', ';']).next().unwrap_or(head).trim();
                return Some(plain(&Name { text: head.to_string(), span: statement.span }, Kind::When, member.span));
            }
        };
        written_name(member).filter(|n| !n.text.is_empty()).map(|name| plain(name, kind, member.span))
    }

    /// Puts what stands between `#region` and `#endregion` in an entry of its own.
    fn regions(&self, file: usize, class: Span, entries: Vec<Entry>) -> Vec<Entry> {
        let source = self.source(file);
        let mut open: Vec<Entry> = Vec::new();
        let mut out = Vec::new();
        let mut entries = entries.into_iter().peekable();
        fn close(open: &mut Vec<Entry>, out: &mut Vec<Entry>, end: u32) {
            if let Some(mut region) = open.pop() {
                region.span.end = end;
                open.last_mut().map_or(&mut *out, |o| &mut o.inside).push(region);
            }
        }
        let marks = source.parsed.comments.iter().filter(|c| c.text.starts_with('#') && c.span.start >= class.start);
        for mark in marks {
            while let Some(entry) = entries.next_if(|e| e.span.start < mark.span.start) {
                open.last_mut().map_or(&mut out, |o| &mut o.inside).push(entry);
            }
            if let Some(name) = mark.text.strip_prefix("#region") {
                let name = if name.trim().is_empty() { "region" } else { name.trim() };
                open.push(plain(&Name { text: name.to_string(), span: mark.span }, Kind::Region, mark.span));
            } else {
                close(&mut open, &mut out, mark.span.end);
            }
        }
        for entry in entries {
            open.last_mut().map_or(&mut out, |o| &mut o.inside).push(entry);
        }
        while !open.is_empty() {
            close(&mut open, &mut out, class.end);
        }
        out
    }
}

fn plain(name: &Name, kind: Kind, span: Span) -> Entry {
    // The name has to be inside the whole.
    let span = Span { start: span.start.min(name.span.start), end: span.end.max(name.span.end) };
    Entry { name: name.text.clone(), kind, span, name_span: name.span, inside: Vec::new() }
}
