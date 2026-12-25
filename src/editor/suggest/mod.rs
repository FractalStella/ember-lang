//! Suggestions while typing.

mod code;
mod members;
mod texts;
mod whole;

use super::names::Thing;
use super::place::{Around, Inside, Place};
use super::{Edit, View};
use crate::check::world::Member;
use crate::source::Span;
use crate::types::{ClassId, Type};
pub use code::Switch;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Function,
    Field,
    Variable,
    Class,
    Enum,
    EnumValue,
    Signal,
    Constant,
    Word,
    Namespace,
    State,
    File,
    Node,
    /// Written out in full
    Whole,
    Text,
}

/// One suggestion. `text` takes the place of the word before the cursor.
#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub kind: Kind,
    /// Its type, or what it looks like.
    pub detail: String,
    pub text: String,
    /// What has to match the word that was typed, when that isn't the label.
    pub filter: Option<String>,
    /// Lower comes first.
    pub order: u8,
    pub doc: String,
    /// Changes elsewhere in the file: a `using` line, or `?.` for `.`.
    pub edits: Vec<Edit>,
}

impl Item {
    fn new(label: impl Into<String>, kind: Kind, detail: impl Into<String>, order: u8) -> Item {
        let label = label.into();
        Item { text: label.clone(), label, kind, detail: detail.into(), filter: None, order, doc: String::new(), edits: Vec::new() }
    }

    fn writes(self, text: impl Into<String>) -> Item {
        Item { text: text.into(), ..self }
    }

    fn found_by(self, filter: impl Into<String>) -> Item {
        Item { filter: Some(filter.into()), ..self }
    }
}

/// The best place in the list.
const FIRST: u8 = 0;

impl View<'_, '_> {
    /// What fits at the cursor, the most likely first. `span` is the word it takes the place of.
    pub fn suggest(&self, path: &str, at: u32) -> (Span, Vec<Item>) {
        let nothing = (Span { start: at, end: at }, Vec::new());
        let Some(file) = self.file(path) else { return nothing };
        let text = &self.source(file).text;
        let (span, mut items) = match self.inside(file, at) {
            Inside::Nothing => return nothing,
            Inside::Text { place, written } => (word_before(text, at), self.texts(&place, &written)),
            Inside::Node { place, written, unique } => (word_before(text, at), self.nodes(file, &place, &written, unique)),
            Inside::Code(place) => (place.word, self.code(file, &place)),
        };
        let typed = span.text(text).to_lowercase();
        items.retain(|i| fits(&typed, i.filter.as_ref().unwrap_or(&i.label)));
        let starts = |i: &Item| i.filter.as_ref().unwrap_or(&i.label).to_lowercase().starts_with(&typed);
        items.sort_by_cached_key(|i| (!starts(i), i.order, i.label.to_lowercase()));
        items.dedup_by(|b, a| a.label == b.label && a.kind == b.kind);
        (span, items)
    }

    /// The same after a space that was just typed. Nearly everything fits nearly everywhere, and a list in the way of `Enter`
    /// is worse than none, so in code only a few words bring one.
    pub fn suggest_after_space(&self, path: &str, at: u32) -> (Span, Vec<Item>) {
        const ASKS: [&str; 7] = ["as", "go", "is", "new", "using", "when", "with"];
        let is_asking = self.file(path).is_some_and(|file| match self.inside(file, at) {
            Inside::Code(place) => {
                let word = place.word_before(0);
                ASKS.contains(&word) || word == "not" && place.word_before(1) == "is"
            }
            _ => true,
        });
        if is_asking { self.suggest(path, at) } else { (Span { start: at, end: at }, Vec::new()) }
    }

    fn code(&self, file: usize, place: &Place) -> Vec<Item> {
        let before = place.word_before(0);
        if matches!(place.sign_before(0), "." | "?.") {
            return self.after_dot(file, place);
        }
        match before {
            "using" | "namespace" => return self.namespaces(),
            "go" => return self.states(place.class),
            "new" => return self.types(file, place, true),
            "is" | "as" => return self.types(file, place, false),
            "not" if place.word_before(1) == "is" => return self.types(file, place, false),
            "with" if place.around == Around::Code => {
                return crate::check::TRANSITIONS.iter().map(|t| Item::new(*t, Kind::Word, "movement", FIRST)).collect();
            }
            "when" => return self.when_sources(place),
            _ => {}
        }
        match &place.around {
            Around::File => self.file_start(file, place),
            Around::Members => self.in_class(file, place),
            Around::Parameters if matches!(place.sign_before(0), "(" | ",") => self.types(file, place, false),
            Around::Parameters | Around::Enum => Vec::new(),
            Around::Accessors => ["get", "set"].map(|w| Item::new(w, Kind::Word, "", FIRST)).into(),
            Around::Fields(new) if matches!(place.sign_before(0), "{" | ",") => self.fields_of_new(file, place, *new),
            Around::Switch if place.starts || place.sign_before(0) == "," => self.arms(file, place),
            _ => self.in_code(file, place),
        }
    }

    /// `using Game.Map;` when the class needs it.
    pub fn using_edit(&self, file: usize, class: ClassId) -> Vec<Edit> {
        let Some(needed) = self.world().needed_using(class, file) else { return Vec::new() };
        vec![self.add_using(file, needed)]
    }

    pub fn add_using(&self, file: usize, namespace: &str) -> Edit {
        let source = self.source(file);
        let tree = &source.parsed.file;
        if let Some(last) = tree.usings.last() {
            return Edit { span: Span { start: last.span.end, end: last.span.end }, text: format!("\nusing {namespace};") };
        }
        let at = tree.namespace.as_ref().map(|n| n.span.start).or(tree.main.as_ref().map(|c| c.span.start)).unwrap_or(0);
        // Above the `///` lines and tags of the class.
        let mut start = line_start(&source.text, at as usize);
        while start > 0 {
            let above = line_start(&source.text, start - 1);
            if !source.text[above..start].trim_start().starts_with(['/', '[']) {
                break;
            }
            start = above;
        }
        // Some programs start a file with an invisible mark, and it has to stay in front.
        let start = if start == 0 && source.text.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { start };
        Edit { span: Span::new(start, start), text: format!("using {namespace};\n\n") }
    }

    /// A member as a suggestion.
    fn member_item(&self, member: &Member, order: u8) -> Item {
        use crate::check::world::MemberKind::*;
        let world = self.world();
        let (kind, detail) = match &member.kind {
            Field(field) => (Kind::Field, world.type_name(&field.ty)),
            Constant(ty) => (Kind::Constant, world.type_name(ty)),
            Function(_) => (Kind::Function, self.member_code(member)),
            Signal(_) => (Kind::Signal, self.member_code(member)),
            Enum(_) => (Kind::Enum, "enum".into()),
        };
        let mut item = Item::new(&member.name, kind, detail, order);
        if let Some(owner) = member.owner.filter(|o| world.written(*o).is_some()) {
            item.doc = self.doc(&Thing::Member { owner, state: None, name: member.name.clone() });
        }
        item
    }

    /// The type the value at a place has to have, as far as the checker could tell.
    fn wanted_type(&self, file: usize, word: Span) -> Option<Type> {
        let mut found = None;
        super::each_value(self.source(file), &mut |value| {
            if value.span.end == word.end || (word.start == word.end && value.span.end <= word.end && value.span.start <= word.end) {
                let fits = self.checked.notes[file].fits.get(&value.id);
                if value.span.start == word.start || word.start == word.end {
                    found = fits.cloned().or(found.take());
                }
            }
        });
        found
    }
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// The letters right before the cursor, as editors see a word.
fn word_before(text: &str, at: u32) -> Span {
    let before = &text[..at as usize];
    let word = before.len() - before.trim_end_matches(crate::lexer::is_name_part).len();
    Span::new(before.len() - word, before.len())
}

/// Whether the letters typed are in a name, in that order, starting at the start of one of its words.
fn fits(typed: &str, name: &str) -> bool {
    let Some(first) = typed.chars().next() else { return true };
    let letters: Vec<char> = name.chars().collect();
    let starts_word =
        |i: usize| i == 0 || !letters[i - 1].is_alphanumeric() || (letters[i].is_uppercase() && !letters[i - 1].is_uppercase());
    (0..letters.len()).filter(|i| starts_word(*i) && letters[*i].to_lowercase().next() == Some(first)).any(|start| {
        let mut rest = letters[start..].iter().flat_map(|c| c.to_lowercase());
        typed.chars().all(|c| rest.any(|r| r == c))
    })
}
