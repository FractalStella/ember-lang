//! Scenes (`.tscn`): which nodes they have, of what type and with which script.

use std::collections::HashMap;

#[derive(Debug, Default, Clone)]
pub struct Node {
    pub name: String,
    /// `HUD/Timer`, counted from the root. Empty for the root itself.
    pub path: String,
    /// Nothing when it comes from another scene.
    pub class: Option<String>,
    /// The scene it is a copy of.
    pub scene: Option<String>,
    pub script: Option<String>,
    /// Reachable as `%Name`
    pub is_unique: bool,
    pub groups: Vec<String>,
    pub properties: Vec<(String, String)>,
}

#[derive(Debug, Default, Clone)]
pub struct Scene {
    pub nodes: Vec<Node>,
    /// The scenes in its nodes' fields, such as a `PackedScene bullet`: code creates those.
    pub holds: Vec<String>,
    /// The signals connected in the scene itself.
    pub connected: Vec<String>,
}

/// Part of the text of a scene, with where it starts.
#[derive(Debug, Clone, Copy)]
pub struct Part<'a> {
    pub start: usize,
    pub text: &'a str,
}

/// One `[head key=value]` with the `key = value` parts below it.
#[derive(Debug)]
pub struct Section<'a> {
    pub kind: &'a str,
    /// With its brackets
    pub head: Part<'a>,
    pub lines: Vec<Part<'a>>,
}

pub fn read(text: &str) -> Scene {
    let mut resources: HashMap<String, String> = HashMap::new();
    let mut scene = Scene::default();
    for section in sections(text) {
        let (head, lines) = (section.attributes(), section.values());
        let get = |key: &str| head.get(key).map(|v| v.trim_matches('"').to_string());
        let resource = |value: &str| {
            let id = value.strip_prefix("ExtResource(")?.trim_end_matches(')').trim().trim_matches('"');
            resources.get(id).cloned()
        };
        match section.kind {
            "ext_resource" => {
                if let (Some(id), Some(path)) = (get("id"), get("path")) {
                    resources.insert(id, path);
                }
            }
            "node" => {
                let name = get("name").unwrap_or_default();
                let path = match get("parent").as_deref() {
                    None => String::new(),
                    Some(".") => name.clone(),
                    Some(parent) => format!("{parent}/{name}"),
                };
                let property = |key: &str| lines.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
                let values = lines.iter().flat_map(|(_, value)| value.split("ExtResource(").skip(1));
                let held = values.filter_map(|v| resources.get(v.split(')').next()?.trim().trim_matches('"')));
                scene.holds.extend(held.filter(|path| path.ends_with(".tscn")).cloned());
                scene.nodes.push(Node {
                    name,
                    path,
                    class: get("type"),
                    scene: head.get("instance").and_then(|v| resource(v)),
                    script: property("script").and_then(resource),
                    is_unique: property("unique_name_in_owner") == Some("true"),
                    groups: head.get("groups").map(|g| quoted_parts(g)).unwrap_or_default(),
                    properties: lines.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
                });
            }
            "connection" => scene.connected.extend(get("signal")),
            _ => {}
        }
    }
    scene
}

/// The texts in `["enemies", "targets"]`
fn quoted_parts(list: &str) -> Vec<String> {
    list.split('"').skip(1).step_by(2).map(|part| part.to_string()).collect()
}

/// The class of a resource (`.tres`) and the path of its script.
pub fn read_resource(text: &str) -> Option<(String, Option<String>)> {
    let sections = sections(text);
    let unquoted = |v: &&str| v.trim_matches('"').to_string();
    let class = sections.first()?.attributes().get("type").map(unquoted)?;
    let used = sections.iter().flat_map(Section::values).filter(|(k, _)| *k == "script").last().map(|(_, v)| v);
    let files = sections.iter().filter(|s| s.kind == "ext_resource").map(Section::attributes);
    let script = files.into_iter().find(|f| used == f.get("id").map(|id| format!("ExtResource({id})")).as_deref());
    Some((class, script.and_then(|f| f.get("path").map(unquoted))))
}

/// The sections of a scene or resource. The editor looks for names in them too.
pub fn sections(text: &str) -> Vec<Section<'_>> {
    let mut out: Vec<Section> = Vec::new();
    for part in parts(text) {
        if let Some(inside) = part.text.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
            out.push(Section { kind: inside.split(' ').next().unwrap_or(inside), head: part, lines: Vec::new() });
        } else if let Some(section) = out.last_mut().filter(|_| part.text.contains(" = ")) {
            section.lines.push(part);
        }
    }
    out
}

impl<'a> Section<'a> {
    /// `name="Door" type="Node3D" groups=["a", "b"]`
    pub fn attributes(&self) -> HashMap<&'a str, &'a str> {
        let inside = &self.head.text[1 + self.kind.len()..self.head.text.len() - 1];
        let mut place = Place::default();
        let ends: Vec<usize> = inside.char_indices().filter(|(_, c)| place.is_outside_after(*c) && *c == ' ').map(|(i, _)| i).collect();
        let mut from = 0;
        let mut out = HashMap::new();
        for end in ends.into_iter().chain([inside.len()]) {
            out.extend(inside[from..end].trim().split_once('='));
            from = end;
        }
        out
    }

    pub fn values(&self) -> Vec<(&'a str, &'a str)> {
        self.lines.iter().filter_map(|l| l.text.split_once(" = ")).collect()
    }
}

/// The lines of a text. Values and heads can go over several, as long as a bracket or a text is open.
fn parts(text: &str) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    let (mut start, mut place) = (0, Place::default());
    for (i, c) in text.char_indices() {
        if place.is_outside_after(c) && c == '\n' {
            out.push(Part { start, text: text[start..i].trim_end() });
            (start, place) = (i + 1, Place::default());
        }
    }
    out.push(Part { start, text: text[start..].trim_end() });
    out
}

/// Whether a letter is inside a text or brackets.
#[derive(Default)]
struct Place {
    depth: i32,
    is_text: bool,
    is_escaped: bool,
}

impl Place {
    /// Goes past a letter, and says whether nothing is open behind it.
    fn is_outside_after(&mut self, c: char) -> bool {
        if self.is_text {
            self.is_text = self.is_escaped || c != '"';
            self.is_escaped = !self.is_escaped && c == '\\';
            return false;
        }
        match c {
            '"' => self.is_text = true,
            '(' | '[' | '{' => self.depth += 1,
            ')' | ']' | '}' => self.depth -= 1,
            _ => {}
        }
        !self.is_text && self.depth <= 0
    }
}
