//! Answers what a code editor asks, from the same tree and checks that give the errors. `server` talks to the editor.

pub mod call;
pub mod coloured;
pub mod colours;
pub mod find;
pub mod fixes;
pub mod format;
pub mod gdscript;
pub mod help;
pub mod hints;
pub mod hover;
pub mod json;
pub mod names;
pub mod outline;
pub mod paused;
pub mod place;
pub mod position;
pub mod scenes;
pub mod server;
pub mod suggest;

use crate::ast::{Small, Value};
use crate::check::Checked;
use crate::check::world::World;
use crate::project::Source;
use crate::source::Span;
use crate::walk::{self, Part};
use gdscript::Others;
use names::{Named, Thing};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// Every value written in a file, the outer ones first.
fn each_value<'a>(source: &'a Source, each: &mut dyn FnMut(&'a Value)) {
    each_part(source, &mut |part| {
        if let Part::Value(value) = part {
            each(value);
        }
    });
}

fn each_part<'a>(source: &'a Source, each: &mut dyn FnMut(Part<'a>)) {
    let tree = &source.parsed.file;
    let small = tree.small.iter().filter_map(|s| if let Small::Class(class) = s { Some(class) } else { None });
    for class in tree.main.iter().chain(small) {
        walk::class(class, &mut |part| {
            each(part);
            true
        });
    }
}

/// Part of a file of the project, by its `res://` path.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot {
    pub path: String,
    pub span: Span,
}

/// New text for a part of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub span: Span,
    pub text: String,
}

/// A checked project, with what the editor needs to know on top. What nobody asks for isn't worked out.
pub struct View<'a, 'p> {
    pub checked: &'a Checked<'p>,
    names: Vec<OnceLock<Vec<Named>>>,
    others: OnceLock<BTreeMap<&'p str, Others>>,
}

impl<'a, 'p> View<'a, 'p> {
    pub fn new(checked: &'a Checked<'p>) -> View<'a, 'p> {
        View { checked, names: checked.notes.iter().map(|_| OnceLock::new()).collect(), others: OnceLock::new() }
    }

    pub fn world(&self) -> &'a World<'p> {
        &self.checked.world
    }

    pub fn source(&self, file: usize) -> &'p Source {
        &self.checked.world.project.sources[file]
    }

    /// The number of an Ember file.
    pub fn file(&self, path: &str) -> Option<usize> {
        self.world().project.sources.iter().position(|s| s.path == path)
    }

    /// The text of any script or scene.
    pub fn text(&self, path: &str) -> Option<&'p str> {
        let project = self.world().project;
        self.file(path).map(|f| project.sources[f].text.as_str()).or_else(|| project.texts.get(path).map(|t| t.as_str()))
    }

    /// Every name in an Ember file.
    pub fn names(&self, file: usize) -> &[Named] {
        self.names[file].get_or_init(|| names::read(self.checked, file))
    }

    /// The names in all the GDScript files, scenes and resources.
    pub fn others(&self) -> &BTreeMap<&'p str, Others> {
        self.others.get_or_init(|| {
            let world = self.world();
            let read = |(path, text): (&'p String, &'p String)| {
                let found = match path.rsplit('.').next() {
                    Some("gd") => gdscript::read(world, path, text),
                    Some("tscn" | "tres") => scenes::read(world, path, text),
                    _ => Others::default(),
                };
                (path.as_str(), found)
            };
            world.project.texts.iter().map(read).collect()
        })
    }

    /// The names written at a position: the last letter's end counts too.
    pub fn named_at(&self, path: &str, at: u32) -> Option<&Named> {
        let names = match self.file(path) {
            Some(file) => self.names(file),
            None => self.others().get(path)?.sure.as_slice(),
        };
        let touching = names.iter().filter(|n| n.span.start <= at && at <= n.span.end);
        touching.min_by_key(|n| (n.span.end == at, n.span.end - n.span.start))
    }

    /// Every name in the project, with the path of its file.
    fn all_names(&self) -> impl Iterator<Item = (&str, &Named)> {
        let own = (0..self.names.len()).flat_map(move |f| self.names(f).iter().map(move |n| (self.source(f).path.as_str(), n)));
        own.chain(self.others().iter().flat_map(|(path, others)| others.sure.iter().map(|n| (*path, n))))
    }

    /// Where a name is written for the first time.
    pub fn definition_of(&self, thing: &Thing) -> Option<Spot> {
        let found = self.all_names().find(|(_, n)| n.is_definition && n.thing == *thing);
        found.map(|(path, n)| Spot { path: path.to_string(), span: n.span })
    }
}
