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

/// One `[head key=value]` with the `key = value` lines below it.
struct Section {
    kind: String,
    head: HashMap<String, String>,
    lines: Vec<(String, String)>,
}

pub fn read(text: &str) -> Scene {
    let mut resources: HashMap<String, String> = HashMap::new();
    let mut scene = Scene::default();
    for section in sections(text) {
        let get = |key: &str| section.head.get(key).map(|v| v.trim_matches('"').to_string());
        let resource = |value: &str| {
            let id = value.strip_prefix("ExtResource(")?.trim_end_matches(')').trim().trim_matches('"');
            resources.get(id).cloned()
        };
        match section.kind.as_str() {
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
                let property = |key: &str| section.lines.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
                let values = section.lines.iter().flat_map(|(_, value)| value.split("ExtResource(").skip(1));
                let held = values.filter_map(|v| resources.get(v.split(')').next()?.trim().trim_matches('"')));
                scene.holds.extend(held.filter(|path| path.ends_with(".tscn")).cloned());
                scene.nodes.push(Node {
                    name,
                    path,
                    class: get("type"),
                    scene: section.head.get("instance").and_then(|v| resource(v)),
                    script: property("script").and_then(resource),
                    is_unique: property("unique_name_in_owner") == Some("true"),
                    groups: section.head.get("groups").map(|g| quoted_parts(g)).unwrap_or_default(),
                    properties: section.lines.clone(),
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
    let unquoted = |v: &String| v.trim_matches('"').to_string();
    let class = sections.first()?.head.get("type").map(unquoted)?;
    let used = sections.iter().flat_map(|s| &s.lines).rev().find(|(k, _)| k == "script").map(|(_, v)| v.as_str());
    let script =
        sections.iter().find(|s| s.kind == "ext_resource" && used == s.head.get("id").map(|id| format!("ExtResource({id})")).as_deref());
    Some((class, script.and_then(|s| s.head.get("path")).map(unquoted)))
}

fn sections(text: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        // Values and heads can go over several lines, as long as a bracket or a text is open.
        let mut whole = line.to_string();
        while is_open(&whole) {
            let Some(next) = lines.next() else { break };
            whole.push('\n');
            whole.push_str(next);
        }
        if let Some(head) = whole.strip_prefix('[').and_then(|h| h.trim_end().strip_suffix(']')) {
            let (kind, rest) = head.split_once(' ').unwrap_or((head, ""));
            out.push(Section { kind: kind.to_string(), head: attributes(rest), lines: Vec::new() });
        } else if let (Some((key, value)), Some(section)) = (whole.split_once(" = "), out.last_mut()) {
            section.lines.push((key.to_string(), value.to_string()));
        }
    }
    out
}

/// Calls `each` with every letter outside a text and the depth of brackets there. Gives the depth at the end, or
/// `None` when a text is still open.
fn scan(text: &str, mut each: impl FnMut(usize, char, i32)) -> Option<i32> {
    let (mut depth, mut quoted, mut escaped) = (0, false, false);
    for (i, c) in text.char_indices() {
        if quoted {
            quoted = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '"' => quoted = true,
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            _ => {}
        }
        each(i, c, depth);
    }
    (!quoted).then_some(depth)
}

fn is_open(text: &str) -> bool {
    scan(text, |_, _, _| {}).is_none_or(|depth| depth > 0)
}

/// `name="Door" type="Node3D" groups=["a", "b"]`
fn attributes(text: &str) -> HashMap<String, String> {
    let mut ends = Vec::new();
    scan(text, |i, c, depth| {
        if c == ' ' && depth == 0 {
            ends.push(i);
        }
    });
    ends.push(text.len());
    let mut from = 0;
    let mut out = HashMap::new();
    for end in ends {
        if let Some((key, value)) = text[from..end].trim().split_once('=') {
            out.insert(key.to_string(), value.to_string());
        }
        from = end;
    }
    out
}
