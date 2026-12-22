//! The names in scenes (`.tscn`) and resources (`.tres`) that Ember knows: scripts, fields given a value in the inspector,
//! connected signals, and what animations change or call.

use super::gdscript::Others;
use super::names::{Named, Thing};
use crate::check::world::{Language, World};
use crate::source::Span;
use crate::types::ClassId;
use std::collections::HashMap;

pub fn read(world: &World, path: &str, text: &str) -> Others {
    let mut reader = Reader { world, scene: path, out: Others::default(), files: HashMap::new(), animated: Vec::new() };
    let nodes = world.project.scenes.get(path).map(|s| s.nodes.as_slice()).unwrap_or_default();
    // An animation counts its paths from the parent of its player.
    let players = nodes.iter().filter(|n| n.class.as_deref() == Some("AnimationPlayer"));
    reader.animated = players.map(|n| n.path.rsplit_once('/').map_or("", |(parent, _)| parent).to_string()).collect();
    let mut nodes = nodes.iter();
    for section in sections(text) {
        let (start, head) = section[0];
        let kind = head.trim_start_matches('[').split([' ', ']']).next().unwrap_or("");
        match kind {
            "ext_resource" => reader.used_file(start, head),
            "node" => {
                let Some(node) = nodes.next() else { continue };
                if let Some((span, _)) = attribute(start, head, "name") {
                    let thing = Thing::Node { scene: path.to_string(), path: node.path.clone() };
                    reader.add(span, thing, true);
                }
                reader.groups(start, head);
                let class = world.node_class(path, &node.path).filter(|c| world.script(*c).is_some());
                reader.fields(&section[1..], class);
            }
            "connection" => reader.connection(start, head),
            "gd_resource" => {
                if let Some((span, name)) = attribute(start, head, "script_class")
                    && let Some(class) = world.class_named(name, usize::MAX)
                {
                    reader.add(span, Thing::Class(class), false);
                }
            }
            "resource" | "sub_resource" => {
                let script = section.iter().find_map(|(_, line)| line.strip_prefix("script = ")).and_then(|v| reader.file_of(v));
                reader.fields(&section[1..], script.and_then(|s| world.by_path.get(&s)).copied());
                if attribute(start, head, "type").is_some_and(|(_, ty)| ty == "Animation") {
                    reader.animation(&section[1..]);
                }
            }
            _ => {}
        }
    }
    reader.out
}

type Line<'a> = (usize, &'a str);

/// The lines of each `[head]`, with where they start.
fn sections(text: &str) -> Vec<Vec<Line<'_>>> {
    let mut out: Vec<Vec<Line>> = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let is_head = line.starts_with('[') && line.trim_end().ends_with(']');
        let entry = (at, line.trim_end());
        match out.last_mut().filter(|_| !is_head) {
            Some(section) => section.push(entry),
            None if is_head => out.push(vec![entry]),
            None => {}
        }
        at += line.len();
    }
    out
}

/// Where the value of `key="value"` is in a head.
fn attribute<'a>(start: usize, head: &'a str, key: &str) -> Option<(Span, &'a str)> {
    let from = head.find(&format!(" {key}=\""))? + key.len() + 3;
    let length = head[from..].find('"')?;
    Some((Span::new(start + from, start + from + length), &head[from..from + length]))
}

struct Reader<'a, 'p> {
    world: &'a World<'p>,
    scene: &'a str,
    out: Others,
    /// The files it uses, by their id in it.
    files: HashMap<String, String>,
    /// The nodes that the animations of this scene count from.
    animated: Vec<String>,
}

impl Reader<'_, '_> {
    fn add(&mut self, span: Span, thing: Thing, is_definition: bool) {
        self.out.sure.push(Named { span, thing, is_definition, id: None });
    }

    fn used_file(&mut self, start: usize, head: &str) {
        let Some((span, path)) = attribute(start, head, "path") else { return };
        if let Some((_, id)) = attribute(start, head, "id") {
            self.files.insert(id.to_string(), path.to_string());
        }
        self.add(span, Thing::File(path.to_string()), false);
        if let Some(class) = self.world.by_path.get(path) {
            self.add(span, Thing::Class(*class), false);
        }
    }

    /// The path of `ExtResource("1_abc")`
    fn file_of(&self, value: &str) -> Option<String> {
        self.files.get(value.strip_prefix("ExtResource(\"")?.split('"').next()?).cloned()
    }

    fn groups(&mut self, start: usize, head: &str) {
        let Some(from) = head.find(" groups=[").map(|i| i + " groups=[".len()) else { return };
        let mut at = from;
        let list = &head[from..head[from..].find(']').map_or(head.len(), |i| from + i)];
        for (i, part) in list.split('"').enumerate() {
            if i % 2 == 1 {
                self.add(Span::new(start + at, start + at + part.len()), Thing::Group(part.to_string()), false);
            }
            at += part.len() + 1;
        }
    }

    /// `speed = 3.0` below a node or resource with a script.
    fn fields(&mut self, lines: &[Line], class: Option<ClassId>) {
        for (start, line) in lines {
            let Some((name, _)) = line.split_once(" = ") else { continue };
            let span = Span::new(*start, start + name.len());
            class.iter().for_each(|class| _ = self.member(*class, name, span));
        }
    }

    /// Whether the class has that member.
    fn member(&mut self, class: ClassId, name: &str, span: Span) -> bool {
        let Some(owner) = self.world.member(class, name).and_then(|m| m.owner) else { return false };
        if self.world.script(owner).is_some_and(|c| matches!(c.language, Language::Ember | Language::GDScript)) {
            self.add(span, Thing::Member { owner, state: None, name: name.to_string() }, false);
        }
        true
    }

    fn connection(&mut self, start: usize, head: &str) {
        for (what, node) in [("signal", "from"), ("method", "to")] {
            let (Some((span, name)), Some((_, path))) = (attribute(start, head, what), attribute(start, head, node)) else { continue };
            let class = self.world.node_class(self.scene, if path == "." { "" } else { path });
            if !class.is_some_and(|c| self.member(c, name, span)) {
                self.out.unsure.push((span, name.to_string()));
            }
        }
    }

    /// `tracks/0/path = NodePath("Door:is_open")` and, for calls, `"method": &"open"` in the keys below it.
    fn animation(&mut self, lines: &[Line]) {
        let mut target = None;
        for (start, line) in lines {
            if let Some(from) = line.find("/path = NodePath(\"").map(|i| i + "/path = NodePath(\"".len()) {
                let path = line[from..].split('"').next().unwrap_or("");
                let node = path.split(':').next().unwrap_or("");
                target = self.animated_node(node);
                let mut at = start + from + node.len() + 1;
                for name in path.split(':').skip(1).take(1) {
                    self.member_or_unsure(target, name, Span::new(at, at + name.len()));
                    at += name.len() + 1;
                }
            }
            for (i, before) in line.match_indices("\"method\": &\"") {
                let from = i + before.len();
                let name = line[from..].split('"').next().unwrap_or("");
                self.member_or_unsure(target, name, Span::new(start + from, start + from + name.len()));
            }
        }
    }

    fn animated_node(&self, node: &str) -> Option<ClassId> {
        self.animated.iter().find_map(|root| {
            let path = crate::check::world::resolve_path(root, node)?;
            self.world.node_class(self.scene, &path)
        })
    }

    fn member_or_unsure(&mut self, class: Option<ClassId>, name: &str, span: Span) {
        if !class.is_some_and(|c| self.member(c, name, span)) {
            self.out.unsure.push((span, name.to_string()));
        }
    }
}
