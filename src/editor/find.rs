//! Go to definition, find references and rename, in Ember files, GDScript and scenes.

use super::names::{Named, Thing};
use super::{Edit, Spot, View};
use crate::check;
use crate::check::linq;
use crate::check::world::{Language, MemberKind};
use crate::lexer::{self, Kind, Piece};
use crate::parser::RESERVED;
use crate::source::{Lines, Problem, Span};
use crate::types::ClassId;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Where a name leads to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Spot(Spot),
    /// A page of Godot's docs: `Node`, `Node.add_child`
    Godot(String),
    /// A word that Ember's own help explains.
    Help(String),
}

/// What a rename would change.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Rename {
    pub sure: BTreeMap<String, Vec<Edit>>,
    /// The same name, in a text or in GDScript that doesn't say its types: the user has to choose.
    pub unsure: BTreeMap<String, Vec<Edit>>,
}

impl View<'_, '_> {
    pub fn definition(&self, path: &str, at: u32) -> Vec<Target> {
        let Some(named) = self.named_at(path, at) else { return self.word_help(path, at) };
        // From an `override` on to the one it replaces.
        if let (true, Thing::Member { owner, state, name }) = (named.is_definition, &named.thing)
            && let Some(above) = self.replaced(*owner, state.as_deref(), name)
        {
            return self.targets(&above);
        }
        self.targets(&named.thing)
    }

    fn word_help(&self, path: &str, at: u32) -> Vec<Target> {
        let Some(file) = self.file(path) else { return Vec::new() };
        let lexed = lexer::lex(&self.source(file).text);
        let word = lexed.tokens.iter().find(|t| t.span.start <= at && at < t.span.end).and_then(|t| match &t.kind {
            Kind::Word(word) => super::hover::help(word).map(|_| word.clone()),
            Kind::Degrees(_) => Some("deg".into()),
            _ => None,
        });
        word.map(Target::Help).into_iter().collect()
    }

    /// The version of a member that another class or Godot has, and this one takes the place of.
    fn replaced(&self, owner: ClassId, state: Option<&str>, name: &str) -> Option<Thing> {
        let world = self.world();
        let own = match state {
            Some(state) => world.state(owner, state).into_iter().find(|(c, _)| *c == owner)?.1.members.get(name)?,
            None => world.script(owner)?.members.get(name)?,
        };
        if let MemberKind::Function(function) = &own.kind
            && let Some(callback) = &function.callback
        {
            let class = world.parent_godot_class(owner)?;
            let (_, has) = world.godot.member(class, callback)?;
            return Some(Thing::Member { owner: has, state: None, name: callback.clone() });
        }
        if let Some(state) = state {
            let above = world.state(owner, state).into_iter().find(|(c, s)| *c != owner && s.members.contains_key(name));
            return above.map(|(owner, _)| Thing::Member { owner, state: Some(state.to_string()), name: name.to_string() });
        }
        let interfaces = world.script(owner)?.interfaces.iter().find_map(|i| world.member(*i, name));
        let above = world.parent(owner).and_then(|p| world.member(p, name)).or(interfaces)?;
        Some(Thing::Member { owner: above.owner?, state: None, name: name.to_string() })
    }

    fn targets(&self, thing: &Thing) -> Vec<Target> {
        let world = self.world();
        let start_of = |path: &str| vec![Target::Spot(Spot { path: path.to_string(), span: Span::default() })];
        match thing {
            Thing::Member { owner, name, .. } if world.script(*owner).is_none() => {
                return vec![Target::Godot(format!("{}.{name}", world.class_name(*owner)))];
            }
            Thing::Member { owner, .. } if world.script(*owner).is_some_and(|c| c.language == Language::Runtime) => {
                return vec![Target::Help("cast_ray".into())];
            }
            Thing::Class(class) => match world.script(*class) {
                None => return vec![Target::Godot(world.class_name(*class).to_string())],
                Some(script) if script.language == Language::Runtime => return vec![Target::Help("cast_ray".into())],
                Some(script) if self.definition_of(thing).is_none() => return start_of(&script.path),
                Some(_) => {}
            },
            Thing::Enum(id) | Thing::EnumValue(id, _) if (id.0 as usize) < world.godot.enums.len() => {
                let e = world.enumeration(*id);
                return vec![Target::Godot(format!("{}.{}", e.owner.map_or("@GlobalScope", |o| world.class_name(o)), e.name))];
            }
            Thing::ValueType(name) => return vec![Target::Godot(if name == "string" { "String".into() } else { name.clone() })],
            Thing::ValueMember { of, name } => return vec![Target::Godot(format!("{of}.{name}"))],
            Thing::Global(name) => return vec![Target::Godot(format!("@GlobalScope.{name}"))],
            Thing::Singleton(name) => return vec![Target::Godot(name.clone())],
            Thing::Ember(word) => {
                let replaces = linq::godot_function(word);
                return vec![replaces.map_or(Target::Help(word.clone()), |f| Target::Godot(format!("Array.{f}")))];
            }
            Thing::Autoload(name) => {
                let Some(path) = world.project.settings.autoloads.get(name) else { return Vec::new() };
                return match world.by_path.get(path) {
                    Some(class) => self.targets(&Thing::Class(*class)),
                    None => start_of(path),
                };
            }
            Thing::File(path) => return if world.project.files.contains(path) { start_of(path) } else { Vec::new() },
            Thing::Input(name) => return self.input_action(name).into_iter().map(Target::Spot).collect(),
            _ => {}
        }
        let family = self.family(thing);
        let all = self.all_names().filter(|(_, n)| n.is_definition);
        let exact: Vec<(&str, &Named)> = all.filter(|(_, n)| family.contains(&n.thing)).collect();
        let own: Vec<&(&str, &Named)> = exact.iter().filter(|(_, n)| n.thing == *thing).collect();
        // A function that only states have is asked for by the class: any of them.
        let chosen = if own.is_empty() { exact.iter().collect() } else { own };
        chosen.into_iter().map(|(path, n)| Target::Spot(Spot { path: path.to_string(), span: n.span })).collect()
    }

    fn input_action(&self, name: &str) -> Option<Spot> {
        self.world().project.texts.iter().find_map(|(path, text)| {
            let section = text.find("\n[input]")?;
            let start = section + text[section..].find(&format!("\n{name}={{"))? + 1;
            Some(Spot { path: path.clone(), span: Span::new(start, start + name.len()) })
        })
    }

    /// Everything that has to keep the same name: a function with all its `override`s, in classes and states.
    pub fn family(&self, thing: &Thing) -> Vec<Thing> {
        let Thing::Member { owner, state, name } = thing else { return vec![thing.clone()] };
        let world = self.world();
        if world.script(*owner).is_none() {
            return vec![thing.clone()];
        }
        // A variable in a state belongs to that state alone.
        let only_state = state.as_deref().filter(|s| {
            let member = world.state(*owner, s).into_iter().find_map(|(_, s)| s.members.get(name));
            !matches!(member.map(|m| &m.kind), Some(MemberKind::Function(_)))
        });
        let has = |class: &ClassId| {
            world.script(*class).is_some_and(|c| match only_state {
                Some(only) => c.states.iter().any(|s| s.name == only && s.members.contains_key(name)),
                None => c.members.contains_key(name) || c.states.iter().any(|s| s.members.contains_key(name)),
            })
        };
        let mut owners = vec![*owner];
        let lines: Vec<Vec<ClassId>> = world.scripts().map(|(id, _)| self.above(id).into_iter().filter(has).collect()).collect();
        loop {
            let before = owners.len();
            for line in &lines {
                if line.iter().any(|c| owners.contains(c)) {
                    let new: Vec<ClassId> = line.iter().filter(|c| !owners.contains(c)).copied().collect();
                    owners.extend(new);
                }
            }
            if owners.len() == before {
                break;
            }
        }
        let mut out = Vec::new();
        for owner in owners {
            let member = |state: Option<String>| Thing::Member { owner, state, name: name.clone() };
            if only_state.is_none() {
                out.push(member(None));
            }
            let states = world.script(owner).map(|c| c.states.as_slice()).unwrap_or_default();
            let states = states.iter().filter(|s| only_state.is_none_or(|only| only == s.name) && s.members.contains_key(name));
            out.extend(states.map(|s| member(Some(s.name.clone()))));
        }
        out
    }

    /// A class with everything it is built on, interfaces too.
    pub fn above(&self, class: ClassId) -> Vec<ClassId> {
        let mut out = Vec::new();
        let mut open = vec![class];
        while let Some(class) = open.pop() {
            if !out.contains(&class) {
                out.push(class);
                open.extend(self.world().parent(class));
                open.extend(self.world().script(class).iter().flat_map(|c| c.interfaces.iter().copied()));
            }
        }
        out
    }

    /// Everywhere a thing is used.
    pub fn references(&self, thing: &Thing, with_definition: bool) -> Vec<Spot> {
        let family = self.family(thing);
        let used = self.all_names().filter(|(_, n)| (with_definition || !n.is_definition) && family.contains(&n.thing));
        let mut out: Vec<Spot> = used.map(|(path, n)| Spot { path: path.to_string(), span: n.span }).collect();
        out.sort();
        out.dedup();
        out
    }

    /// The name at a place, when it can be changed. Says why not otherwise.
    pub fn can_rename(&self, path: &str, at: u32) -> Result<&Named, String> {
        let named = self.named_at(path, at).ok_or("there is no name here")?;
        let world = self.world();
        let godots = |name: &str| Err(format!("{name} is Godot's"));
        match &named.thing {
            Thing::Member { owner, name, .. } => {
                if world.script(*owner).is_none_or(|c| c.language == Language::Runtime) {
                    return godots(name);
                }
                if world.is_open(*owner) {
                    return Err(format!("{name} is in C#: rename it there"));
                }
                for thing in self.family(&named.thing) {
                    let Thing::Member { owner, state, .. } = &thing else { continue };
                    let states = world.script(*owner).map(|c| c.states.as_slice()).unwrap_or_default();
                    let members = match state {
                        Some(state) => states.iter().find(|s| s.name == *state).map(|s| &s.members),
                        None => world.script(*owner).map(|c| &c.members),
                    };
                    let kind = members.and_then(|m| m.get(name)).map(|m| &m.kind);
                    let is_called = matches!(kind, Some(MemberKind::Function(f)) if f.callback.is_some());
                    if is_called || (state.is_some() && matches!(name.as_str(), "enter" | "exit")) {
                        return Err(format!("{name} is called by this name, so it can't have another one"));
                    }
                }
            }
            Thing::Class(class) => match world.script(*class).map(|c| c.language) {
                None | Some(Language::Runtime) => return godots(world.class_name(*class)),
                Some(Language::CSharp) => return Err(format!("{} is in C#: rename it there", world.class_name(*class))),
                Some(_) => {}
            },
            Thing::Enum(id) | Thing::EnumValue(id, _) if (id.0 as usize) < world.godot.enums.len() => {
                return godots(&world.enumeration(*id).name);
            }
            Thing::Local(..) | Thing::State { .. } | Thing::Enum(_) | Thing::EnumValue(..) | Thing::Namespace(_) => {}
            Thing::Node { .. } => return Err("rename the node in its scene".into()),
            Thing::Autoload(_) => return Err("rename the autoload in the project's settings".into()),
            Thing::Input(_) => return Err("rename the input action in the project's settings".into()),
            Thing::File(_) => return Err("rename the file itself".into()),
            Thing::Group(_) => return Err("groups can't be renamed from here".into()),
            Thing::ValueType(name) | Thing::ValueMember { name, .. } | Thing::Global(name) | Thing::Singleton(name) => return godots(name),
            Thing::Ember(word) => return Err(format!("{word} is a word of Ember")),
        }
        Ok(named)
    }

    pub fn rename(&self, path: &str, at: u32, new: &str) -> Result<Rename, String> {
        let named = self.can_rename(path, at)?;
        let is_word = new.starts_with(lexer::is_name_start) && new.chars().all(lexer::is_name_part);
        if !is_word && !matches!(named.thing, Thing::Namespace(_)) {
            return Err(format!("\"{new}\" can't be a name"));
        }
        if RESERVED.contains(&new) {
            return Err(format!("{new} can't be a name, Ember uses it"));
        }
        let old = named.span.text(self.text(path).unwrap_or_default());
        let mut out = Rename::default();
        for spot in self.references(&named.thing, true) {
            // The path of a script, or another name given to it by `using`, stays.
            if self.text(&spot.path).is_some_and(|text| spot.span.text(text) == old) {
                out.sure.entry(spot.path).or_default().push(Edit { span: spot.span, text: new.to_string() });
            }
        }
        if matches!(named.thing, Thing::Member { .. }) {
            for spot in self.unsure(old) {
                out.unsure.entry(spot.path).or_default().push(Edit { span: spot.span, text: new.to_string() });
            }
        }
        self.is_free(&named.thing, new)?;
        self.try_out(&out, &named.thing, new)?;
        Ok(out)
    }

    /// Places with the same name that may be about something else.
    pub fn unsure(&self, name: &str) -> Vec<Spot> {
        let mut out = Vec::new();
        for source in &self.world().project.sources {
            for span in texts_in(&source.text, Span::new(0, source.text.len())) {
                let found = path_parts(span, &source.text).filter(|part| part.text(&source.text) == name);
                out.extend(found.map(|span| Spot { path: source.path.clone(), span }));
            }
        }
        for (path, others) in self.others() {
            let same = others.unsure.iter().filter(|(_, word)| word == name);
            out.extend(same.map(|(span, _)| Spot { path: path.to_string(), span: *span }));
        }
        out
    }

    /// A class can't have two members of one name, also not with the classes it is built on. GDScript has no other check for it.
    fn is_free(&self, thing: &Thing, new: &str) -> Result<(), String> {
        let world = self.world();
        let owners: Vec<ClassId> =
            self.family(thing).iter().filter_map(|t| if let Thing::Member { owner, .. } = t { Some(*owner) } else { None }).collect();
        for (id, class) in world.scripts() {
            let is_related = owners.iter().any(|o| world.is_built_on(id, *o) || world.is_built_on(*o, id));
            if is_related && class.members.contains_key(new) {
                return Err(format!("{} already has {new}", class.name));
            }
        }
        for owner in owners {
            if world.member(owner, new).is_some() {
                return Err(format!("{new} is Godot's"));
            }
            let godots = world.parent_godot_class(owner);
            if godots.is_some_and(|g| world.godot.callback(g, new).is_some()) {
                return Err(format!("Godot calls {new} by itself"));
            }
        }
        let is_in_state = matches!(thing, Thing::Member { state: Some(_), .. });
        if is_in_state && matches!(new, "enter" | "exit") { Err(format!("a state calls {new} by itself")) } else { Ok(()) }
    }

    /// Checks the whole project with the new name in it: nothing may break, and every name must still mean the same.
    fn try_out(&self, rename: &Rename, thing: &Thing, new: &str) -> Result<(), String> {
        let project = self.world().project;
        let mut changed = project.clone();
        for (path, edits) in &rename.sure {
            if let Some(text) = self.text(path) {
                changed.add(path.trim_start_matches("res://"), apply(text, edits));
            }
        }
        let after = check::check(&changed, self.world().godot);
        for ((before, after), source) in self.checked.problems.files.iter().zip(&after.problems.files).zip(&project.sources) {
            let edits = rename.sure.get(&source.path).map_or(&[][..], |e| e.as_slice());
            // A mistake that was there may be told in other words now, such as without the name it suggested.
            let was_there =
                |p: &Problem| before.iter().any(|b| b.message == p.message || b.is_error() && moved(b.span.start, edits) == p.span.start);
            let is_new = |p: &&Problem| p.is_error() && !was_there(p);
            if let Some(problem) = after.iter().find(is_new) {
                return Err(format!("that would break {}: {}", source.short_name(), problem.message));
            }
        }
        let count = |checked: &check::Checked| checked.problems.files.iter().flatten().filter(|p| p.is_error()).count();
        if count(&after) > count(self.checked) {
            return Err("that name is taken".into());
        }
        match self.first_difference(&View::new(&after), rename, thing, new) {
            None => Ok(()),
            Some(Spot { path, span }) => {
                let line = Lines::of(self.text(&path).unwrap_or_default()).line(span.start);
                let word = span.text(self.text(&path).unwrap_or_default());
                Err(format!("that name is taken: {word} in {}:{line} would mean something else", path.trim_start_matches("res://")))
            }
        }
    }

    /// The first name that means something else after a rename.
    fn first_difference(&self, after: &View, rename: &Rename, thing: &Thing, new: &str) -> Option<Spot> {
        let family = self.family(thing);
        let mut others = self.others().keys().map(|path| (path.to_string(), None)).collect::<Vec<_>>();
        others.extend((0..self.names.len()).map(|file| (self.source(file).path.clone(), Some(file))));
        for (path, file) in others {
            let names = |view: &'_ View| -> Vec<Named> {
                match file {
                    Some(file) => view.names(file).to_vec(),
                    None => view.others().get(path.as_str()).map(|o| o.sure.clone()).unwrap_or_default(),
                }
            };
            let edits = rename.sure.get(&path).map(|e| e.as_slice()).unwrap_or_default();
            let found: HashSet<(u32, Thing)> = names(after).into_iter().map(|n| (n.span.start, n.thing)).collect();
            let expected: HashMap<(u32, Thing), Span> =
                names(self).into_iter().map(|n| ((moved(n.span.start, edits), self.renamed(n.thing, &family, new)), n.span)).collect();
            let lost = expected.iter().filter(|(name, _)| !found.contains(name)).map(|(_, span)| *span).min_by_key(|s| s.start);
            if let Some(span) = lost {
                return Some(Spot { path, span });
            }
            // In Ember a name that nobody knew is an error, so it may get a meaning. GDScript has names that only Godot knows.
            let gained = found.iter().filter(|name| file.is_none() && !expected.contains_key(name)).map(|(at, _)| *at).min();
            if let Some(at) = gained {
                let start = moved_back(at, edits);
                return Some(Spot { path, span: Span { start, end: start + new.len() as u32 } });
            }
        }
        None
    }

    /// What a thing is called after a rename.
    fn renamed(&self, thing: Thing, family: &[Thing], new: &str) -> Thing {
        let is_same = family.contains(&thing);
        match (thing, family.first()) {
            (Thing::Member { owner, state, .. }, _) if is_same => Thing::Member { owner, state, name: new.into() },
            (Thing::State { owner, .. }, _) if is_same => Thing::State { owner, name: new.into() },
            (Thing::EnumValue(id, _), _) if is_same => Thing::EnumValue(id, new.into()),
            (Thing::Namespace(_), _) if is_same => Thing::Namespace(new.into()),
            // The members of a state go with it.
            (Thing::Member { owner, state: Some(state), name }, Some(Thing::State { owner: first, name: old }))
                if state == *old && self.world().is_built_on(owner, *first) =>
            {
                Thing::Member { owner, state: Some(new.into()), name }
            }
            (thing, _) => thing,
        }
    }
}

/// Where a place of a text is after these changes.
fn moved(at: u32, edits: &[Edit]) -> u32 {
    let before = edits.iter().filter(|e| e.span.start < at);
    before.fold(at, |at, e| at + e.text.len() as u32 - (e.span.end - e.span.start))
}

fn moved_back(at: u32, edits: &[Edit]) -> u32 {
    let mut edits: Vec<&Edit> = edits.iter().collect();
    edits.sort_by_key(|e| e.span.start);
    edits.iter().fold(at, |at, e| if e.span.start < at { at + (e.span.end - e.span.start) - e.text.len() as u32 } else { at })
}

/// Every plain text in a part of an Ember file, without its quotes. Also those inside the `{ }` of other texts.
fn texts_in(text: &str, part: Span) -> Vec<Span> {
    let mut out = Vec::new();
    for token in lexer::lex_part(text, part).tokens {
        match &token.kind {
            Kind::Text(_) => out.push(super::names::inside_quotes(token.span)),
            Kind::Filled(pieces) => out.extend(pieces.iter().flat_map(|p| match p {
                Piece::Value { span, .. } => texts_in(text, *span),
                Piece::Text(_) => Vec::new(),
            })),
            _ => {}
        }
    }
    out
}

/// `Door` and `is_open` of `Door:is_open`
pub(super) fn path_parts(span: Span, text: &str) -> impl Iterator<Item = Span> {
    let mut start = span.start;
    span.text(text).split(':').map(move |part| {
        let found = Span { start, end: start + part.len() as u32 };
        start = found.end + 1;
        found
    })
}

/// A text with these parts replaced. They don't overlap.
/// Where a place in a text is once `edits` are made.
fn moved(at: u32, edits: &[Edit]) -> u32 {
    let before = edits.iter().filter(|e| e.span.end <= at);
    let (grown, gone) = before.fold((0, 0), |(grown, gone), e| (grown + e.text.len() as u32, gone + e.span.end - e.span.start));
    at + grown - gone
}

pub fn apply(text: &str, edits: &[Edit]) -> String {
    let mut edits: Vec<&Edit> = edits.iter().collect();
    edits.sort_by_key(|e| e.span.start);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for edit in edits {
        out.push_str(&text[at..edit.span.start as usize]);
        out.push_str(&edit.text);
        at = edit.span.end as usize;
    }
    out + &text[at..]
}
