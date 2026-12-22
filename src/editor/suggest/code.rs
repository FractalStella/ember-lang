//! Names, types and words, where a statement, value or member is written.

use super::{FIRST, Item, Kind};
use crate::ast::{StatementKind, Value, ValueKind};
use crate::check::world::{Language, MemberKind};
use crate::editor::help;
use crate::editor::place::{Around, Place};
use crate::editor::{View, each_part};
use crate::source::Span;
use crate::types::{ClassId, EnumId, Type};
use crate::walk::Part;

/// Words that start a statement.
const STATEMENTS: &[&str] = &["if", "for", "while", "switch", "return", "break", "continue", "var", "const", "await", "else"];
const GAME_STATEMENTS: &[&str] = &["after", "every", "tween", "cooldown", "check"];
/// Words that can be part of a value.
const VALUES: &[&str] = &["true", "false", "null", "this", "base", "new", "not", "await", "switch", "and", "or", "in", "is", "as"];
/// Words that start a member.
const MEMBERS: &[&str] = &[
    "void",
    "private",
    "protected",
    "static",
    "const",
    "readonly",
    "late",
    "override",
    "abstract",
    "signal",
    "enum",
    "state",
    "when",
    "after",
    "every",
];
const PLAIN_TYPES: &[&str] = &["int", "float", "bool", "string", "Variant", "Action", "Func", "Dictionary"];
const TAGS: &[&str] = &["Export", "Group", "OnReady", "Tool", "Icon", "Rpc"];
/// Functions Ember adds.
const ADDED: &[&str] = &["find", "find_all", "cast_ray", "next_frame", "next_physics_frame", "load", "preload", "range"];

fn words(list: &[&str], order: u8) -> Vec<Item> {
    let item = |word: &&str| {
        let doc = help::tooltip(word).map(|(_, text)| text).unwrap_or_default();
        Item { doc, ..Item::new(*word, Kind::Word, "", order) }
    };
    list.iter().map(item).collect()
}

impl View<'_, '_> {
    pub(super) fn in_code(&self, file: usize, place: &Place) -> Vec<Item> {
        let world = self.world();
        let notes = &self.checked.notes[file];
        let mut items = Vec::new();
        for local in place.variables.iter().rev().filter_map(|id| notes.locals.get(id)) {
            items.push(Item::new(&local.name, Kind::Variable, world.type_name(&local.ty), FIRST));
        }
        if let Some(class) = place.class {
            if let Some(state) = &place.state {
                items.extend(self.state_members(class, state));
            }
            for (member, order) in self.members_of(class, Some(class)) {
                items.push(self.member_item(&member, order + 1));
            }
            items.extend(world.state_names(class).iter().take(1).map(|_| Item::new("state", Kind::Field, "the state it is in", FIRST + 2)));
        }
        items.extend(self.wanted_values(file, place));
        if place.starts {
            items.extend(words(STATEMENTS, FIRST + 2));
            items.extend(words(GAME_STATEMENTS, FIRST + 2));
            let has_states = place.class.is_some_and(|c| !world.state_names(c).is_empty());
            items.extend(words(if has_states { &["go"] } else { &[] }, FIRST + 1));
        } else {
            items.extend(words(&["else", "to", "with", "stays"], FIRST + 5));
        }
        items.extend(words(VALUES, FIRST + 3));
        for name in ADDED {
            let Some((usage, text)) = help::tooltip(name) else { continue };
            items.push(Item { doc: text, ..Item::new(*name, Kind::Function, usage, FIRST + 3) });
        }
        items.extend(self.everywhere());
        items.extend(self.types(file, place, false).into_iter().map(|i| Item { order: i.order + 3, ..i }));
        items.extend(self.argument_names(file, place));
        items
    }

    /// The values that fit best: those of an enum, or `true` and `false`.
    fn wanted_values(&self, file: usize, place: &Place) -> Vec<Item> {
        match self.wanted_type(file, place.word).map(|t| t.solid()) {
            Some(Type::Enum(id)) => self.enum_values(id, place.word, file),
            _ => Vec::new(),
        }
    }

    fn enum_values(&self, id: EnumId, word: Span, file: usize) -> Vec<Item> {
        let world = self.world();
        let e = world.enumeration(id);
        let typed = word.text(&self.source(file).text).to_lowercase();
        let make = |value: &String| {
            let item = Item::new(self.enum_value(id, value), Kind::EnumValue, &e.name, FIRST);
            if value.to_lowercase().starts_with(&typed) { item.found_by(value) } else { item }
        };
        e.values.iter().map(make).collect()
    }

    /// Autoloads, `Input` and its like, and Godot's functions and constants.
    fn everywhere(&self) -> Vec<Item> {
        let world = self.world();
        let mut items = Vec::new();
        for (name, ty) in &world.autoloads {
            items.push(Item::new(name, Kind::Class, format!("autoload {}", world.type_name(ty)), FIRST + 2));
        }
        items.extend(world.godot.singletons.keys().map(|name| Item::new(*name, Kind::Class, "always there", FIRST + 3)));
        for (name, member) in &world.godot.globals {
            let member = crate::check::world::from_godot(name, None, member);
            items.push(self.member_item(&member, FIRST + 4));
        }
        items
    }

    /// `amount:` in a call.
    fn argument_names(&self, file: usize, place: &Place) -> Vec<Item> {
        let is_start = matches!(place.sign_before(0), "(" | ",") && matches!(place.around, Around::Brackets(_));
        let Some((open, _)) = place.call.filter(|_| is_start) else { return Vec::new() };
        let shapes = self.shapes(file, place, open);
        let shape = shapes.into_iter().next().unwrap_or_default();
        shape
            .names
            .iter()
            .map(|name| Item::new(format!("{name}:"), Kind::Field, "parameter", FIRST + 3).writes(format!("{name}: ")))
            .collect()
    }

    pub(super) fn states(&self, class: Option<ClassId>) -> Vec<Item> {
        let names = class.map(|c| self.world().state_names(c)).unwrap_or_default();
        names.into_iter().map(|n| Item::new(n, Kind::State, "state", FIRST)).collect()
    }

    pub(super) fn namespaces(&self) -> Vec<Item> {
        let world = self.world();
        let names = world.scripts().filter_map(|(id, _)| world.namespace(id));
        names.map(|n| Item::new(n, Kind::Namespace, "namespace", FIRST)).collect()
    }

    /// Every type. `only_new` leaves out what `new` can't make.
    pub(super) fn types(&self, file: usize, place: &Place, only_new: bool) -> Vec<Item> {
        let world = self.world();
        let mut items = Vec::new();
        for (id, class) in world.scripts() {
            let is_seen = class.outer.is_none() && class.language != Language::Runtime && (!class.is_private || class.file == file);
            let is_named = world.class_named(&class.name, file) == Some(id);
            if !is_seen || !is_named || (only_new && (class.is_interface || class.is_abstract)) {
                continue;
            }
            let word = if class.is_interface { "interface" } else { "class" };
            let detail = world.namespace(id).map_or(word.to_string(), |n| format!("{word} in {n}"));
            let mut item = Item::new(&class.name, Kind::Class, detail, FIRST);
            item.edits = self.using_edit(file, id);
            item.doc = world.written(id).map(|c| c.doc.clone()).unwrap_or_default();
            items.push(item);
        }
        for class in &world.godot.classes {
            if !class.is_editor && (!only_new || class.can_create) {
                items.push(Item::new(class.name, Kind::Class, "Godot", FIRST + 1));
            }
        }
        if only_new {
            return items;
        }
        items.extend(words(PLAIN_TYPES, FIRST));
        let values =
            world.godot.values.keys().filter(|v| v.starts_with(|c: char| c.is_ascii_uppercase()) && !matches!(**v, "String" | "Array"));
        items.extend(values.map(|v| Item::new(*v, Kind::Class, "value", FIRST + 1)));
        items.extend(world.enum_names.keys().map(|e| Item::new(e, Kind::Enum, "enum", FIRST)));
        for (member, _) in place.class.map(|c| self.members_of(c, Some(c))).unwrap_or_default() {
            if let MemberKind::Enum(_) = member.kind {
                items.push(Item::new(&member.name, Kind::Enum, "enum", FIRST));
            }
        }
        items
    }

    pub(super) fn file_start(&self, file: usize, place: &Place) -> Vec<Item> {
        // `class Player : ` and the interfaces after it
        let is_head = place.tokens.iter().rev().take_while(|t| !t.first || t.kind == crate::lexer::Kind::Sign(":")).count() > 1;
        if matches!(place.sign_before(0), ":" | ",") && is_head {
            return self.types(file, place, false).into_iter().filter(|i| i.kind == Kind::Class && i.detail != "value").collect();
        }
        if place.sign_before(0) == "[" {
            return self.tags();
        }
        if !matches!(place.sign_before(0), "" | ";" | "}" | "]") || !(place.starts || place.word_before(0).is_empty()) {
            return Vec::new();
        }
        words(&["class", "abstract", "interface", "enum", "namespace", "using", "private"], FIRST)
    }

    fn tags(&self) -> Vec<Item> {
        let make = |tag: &&str| {
            let (usage, text) = help::tooltip(&format!("[{tag}]")).unwrap_or(("", String::new()));
            Item { doc: text, ..Item::new(*tag, Kind::Word, usage, FIRST) }
        };
        TAGS.iter().map(make).collect()
    }

    pub(super) fn in_class(&self, file: usize, place: &Place) -> Vec<Item> {
        if place.sign_before(0) == "[" {
            return self.tags();
        }
        if !place.starts {
            return if place.sign_before(0) == "<" || (place.sign_before(0) == "," && place.around == Around::Members) {
                self.types(file, place, false)
            } else {
                self.whole_functions(file, place)
            };
        }
        let mut items = self.whole_functions(file, place);
        if place.word_before(0) == "override" {
            return items;
        }
        items.extend(words(MEMBERS, FIRST + 1));
        items.extend(self.types(file, place, false).into_iter().map(|i| Item { order: i.order + 1, ..i }));
        items
    }

    pub(super) fn fields_of_new(&self, file: usize, place: &Place, new: usize) -> Vec<Item> {
        let at = place.tokens[new].span.start;
        let mut class = None;
        super::super::each_value(self.source(file), &mut |value| {
            if value.span.start == at && matches!(value.kind, ValueKind::New { .. }) {
                class = self.checked.notes[file].ty(value.id).class();
            }
        });
        let Some(class) = class else { return Vec::new() };
        let members = self.members_of(class, place.class).into_iter();
        let fields = members.filter(|(m, _)| matches!(&m.kind, MemberKind::Field(f) if !f.is_readonly));
        fields.map(|(m, order)| self.member_item(&m, order)).map(|i| Item { text: format!("{} = ", i.label), ..i }).collect()
    }

    /// What is still missing in a `switch`, one by one and all at once.
    pub(super) fn arms(&self, file: usize, place: &Place) -> Vec<Item> {
        let Some(found) = self.switch_around(file, place.word.start) else { return self.in_code(file, place) };
        let missing = self.missing_arms(file, &found);
        let after_comma = place.sign_before(0) == "," && !(found.gives.is_some() && after_arm(&place.tokens));
        let mut items: Vec<Item> = Vec::new();
        for name in &missing {
            let item = Item::new(name, Kind::EnumValue, "", FIRST);
            let item = if after_comma { item } else { item.writes(format!("{name} => ")) };
            let typed = place.word.text(&self.source(file).text).to_lowercase();
            let value = name.rsplit('.').next().unwrap_or(name);
            items.push(if value.to_lowercase().starts_with(&typed) { item.found_by(value) } else { item });
        }
        if missing.len() > 1 && !after_comma {
            let indent = self.indent_at(file, place.word.start);
            let name = missing[0].split('.').next().unwrap_or("");
            let all = Item::new(format!("all of {name}"), Kind::Whole, missing.join(", "), FIRST);
            items.push(all.writes(self.write_arms(&found, &missing, &indent)).found_by(name));
        }
        items.extend(words(&["default"], FIRST + 1).into_iter().map(|i| i.writes("default => ")));
        if !after_comma && missing.is_empty() {
            items.extend(self.in_code(file, place));
        }
        items
    }

    /// The innermost `switch` around a place.
    pub fn switch_around(&self, file: usize, at: u32) -> Option<Switch<'_>> {
        let mut found: Option<Switch> = None;
        each_part(self.source(file), &mut |part| {
            let new = match part {
                Part::Statement(s) => match &s.kind {
                    StatementKind::Switch { value, arms } => {
                        let done = arms.iter().map(|a| (a.patterns.as_slice(), a.body.span)).collect();
                        Switch { span: s.span, subject: value, arms: done, gives: None }
                    }
                    _ => return,
                },
                Part::Value(v) => match &v.kind {
                    ValueKind::Switch { value, arms } => {
                        let done = arms.iter().map(|(patterns, value)| (patterns.as_slice(), value.span)).collect();
                        // Without an arm yet, only what it is for says the type.
                        let notes = &self.checked.notes[file];
                        let own = Some(notes.ty(v.id)).filter(|t| !matches!(t, Type::Unknown | Type::Null | Type::Void));
                        let gives = own.or(notes.fits.get(&v.id)).cloned().unwrap_or(Type::Unknown);
                        Switch { span: v.span, subject: value, arms: done, gives: Some(gives) }
                    }
                    _ => return,
                },
            };
            if new.span.start <= at && at <= new.span.end && found.as_ref().is_none_or(|f| f.span.start <= new.span.start) {
                found = Some(new);
            }
        });
        found
    }

    /// `Kind.Food` for each value of the enum that no arm has.
    pub fn missing_arms(&self, file: usize, switch: &Switch) -> Vec<String> {
        let Type::Enum(id) = self.checked.notes[file].ty(switch.subject.id).solid() else { return Vec::new() };
        let e = self.world().enumeration(id);
        let text = &self.source(file).text;
        let done: Vec<&str> =
            switch.arms.iter().flat_map(|a| a.0).map(|p| p.span.text(text).rsplit('.').next().unwrap_or("").trim()).collect();
        e.values.iter().filter(|v| !done.contains(&v.as_str())).map(|v| self.enum_value(id, v)).collect()
    }

    /// The arms as text. The first one starts right where the cursor is.
    pub fn write_arms(&self, switch: &Switch, names: &[String], indent: &str) -> String {
        let arms: Vec<String> = match &switch.gives {
            None => names.iter().map(|n| format!("{n} => {{ }}")).collect(),
            Some(ty) => names.iter().map(|n| format!("{n} => {},", self.starting_value(ty))).collect(),
        };
        arms.join(&format!("\n{indent}"))
    }

    /// What a value of this type is before anybody fills it. An object has no such value: `null` is an error there, for the
    /// user to fill in.
    pub fn starting_value(&self, ty: &Type) -> String {
        match ty {
            Type::Bool => "false".into(),
            Type::Int => "0".into(),
            Type::Float => "0.0".into(),
            Type::Text => "\"\"".into(),
            Type::List(_) => "[]".into(),
            Type::Dictionary(_) => "{}".into(),
            Type::Value(name) => format!("{name}()"),
            Type::Enum(id) => self.world().enumeration(*id).values.first().map_or("null".into(), |v| self.enum_value(*id, v)),
            _ => "null".into(),
        }
    }

    /// `Kind.Food`. Godot's own values for the whole project stand alone: `KEY_SPACE`.
    fn enum_value(&self, id: EnumId, value: &str) -> String {
        let e = self.world().enumeration(id);
        if e.is_godot && e.owner.is_none() { value.into() } else { format!("{}.{value}", e.name) }
    }

    /// The spaces at the start of a line.
    pub fn indent_at(&self, file: usize, at: u32) -> String {
        let text = &self.source(file).text;
        let line = &text[super::line_start(text, at as usize)..];
        line[..line.len() - line.trim_start_matches([' ', '\t']).len()].to_string()
    }
}

/// Whether the last comma ends an arm, as in `Kind.Food => 1,`, and doesn't stand between two patterns.
fn after_arm(tokens: &[crate::lexer::Token]) -> bool {
    let mut depth = 0;
    for token in tokens.iter().rev().skip(1) {
        let crate::lexer::Kind::Sign(sign) = token.kind else { continue };
        match sign {
            ")" | "]" | "}" => depth += 1,
            _ if depth > 0 && matches!(sign, "(" | "[" | "{") => depth -= 1,
            "=>" if depth == 0 => return true,
            "," | "{" if depth == 0 => return false,
            _ => {}
        }
    }
    false
}

/// A `switch`, as a statement or a value.
pub struct Switch<'a> {
    pub span: Span,
    pub subject: &'a Value,
    /// The patterns of each arm, and where what comes after its `=>` is.
    pub arms: Vec<(&'a [Value], Span)>,
    /// The type it gives, for one that is a value.
    pub gives: Option<Type>,
}
