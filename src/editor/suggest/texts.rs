//! Suggestions inside texts and node paths: input actions, files, groups, nodes.

use super::{FIRST, Item, Kind};
use crate::editor::View;
use crate::editor::names::{Thing, groups, text_meaning};
use crate::editor::place::Place;
use crate::lexer;

/// Those that every new game starts with.
const GODOT_INPUTS: &[&str] =
    &["ui_accept", "ui_cancel", "ui_down", "ui_focus_next", "ui_focus_prev", "ui_left", "ui_right", "ui_select", "ui_up"];

impl View<'_, '_> {
    pub(super) fn texts(&self, place: &Place, written: &str) -> Vec<Item> {
        let Some((open, count)) = place.call else { return Vec::new() };
        let function = open.checked_sub(1).map(|i| &place.tokens[i].kind);
        let Some(lexer::Kind::Word(function)) = function else { return Vec::new() };
        let Some(meaning) = text_meaning(function, count) else { return Vec::new() };
        let world = self.world();
        let settings = &world.project.settings;
        let (names, kind, detail): (Vec<String>, Kind, &str) = match meaning(String::new()) {
            Thing::Input(_) => {
                let built_in = GODOT_INPUTS.iter().map(|i| i.to_string()).filter(|i| !settings.inputs.contains(i));
                (settings.inputs.iter().cloned().chain(built_in).collect(), Kind::Text, "input action")
            }
            Thing::Group(_) => (groups(world), Kind::Text, "group"),
            _ => {
                let only_scenes = function == "change_scene_to_file";
                let shown = |f: &&String| if only_scenes { is_scene(f) } else { !f.ends_with(".import") && !f.ends_with(".uid") };
                (world.project.files.iter().filter(shown).cloned().collect(), Kind::File, "")
            }
        };
        // Only the last word is replaced: `res://enemies/zo`
        let done = &written[..written.trim_end_matches(lexer::is_name_part).len()];
        let mut items = Vec::new();
        for name in names {
            let Some(rest) = name.strip_prefix(done) else { continue };
            let order = match kind {
                Kind::File if is_scene(&name) => FIRST,
                _ if name.starts_with("ui_") || kind == Kind::File => FIRST + 1,
                _ => FIRST,
            };
            let last = name.rsplit('/').next().unwrap_or(&name).to_string();
            let item = Item::new(&name, kind, detail, order).writes(rest);
            // `zombie` finds `res://enemies/zombie.tscn`.
            items.push(if kind == Kind::File && done.is_empty() { item.found_by(last) } else { item.found_by(rest) });
        }
        items
    }

    pub(super) fn nodes(&self, file: usize, place: &Place, written: &str, unique: bool) -> Vec<Item> {
        let world = self.world();
        let Some(class) = place.class else { return Vec::new() };
        let quoted = written.starts_with('\'');
        // Editors often write the second quote by themselves.
        let after =
            self.source(file).text[place.word.end as usize..].trim_start_matches(|c| c != '\'' && c != '\n' && lexer::is_name_part(c));
        let end = if after.starts_with('\'') { "" } else { "'" };
        let written = written.trim_start_matches('\'');
        let done = &written[..written.trim_end_matches(lexer::is_name_part).len()];
        let mut items: Vec<Item> = Vec::new();
        let scenes = world.scenes_with(class);
        for (scene, at) in &scenes {
            let short = scene.rsplit('/').next().unwrap_or(scene);
            for (path, name, is_unique) in self.all_nodes(scene, 0) {
                let shown = if unique { is_unique.then_some(name) } else { below(at, &path) };
                let Some(shown) = shown.filter(|s| !s.is_empty()) else { continue };
                let class = world.node_class(scene, &path).map_or("Node", |c| world.class_name(c)).to_string();
                let Some(rest) = shown.strip_prefix(done) else { continue };
                let is_plain = shown.split('/').all(|p| p.starts_with(lexer::is_name_start) && p.chars().all(lexer::is_name_part));
                let text = match () {
                    _ if quoted => format!("{rest}{end}"),
                    _ if is_plain => rest.to_string(),
                    // Half of a path can't get quotes any more.
                    _ if !done.is_empty() => continue,
                    _ => format!("'{shown}'"),
                };
                let detail = if scenes.len() > 1 { format!("{class}, {short}") } else { class };
                let depth = shown.matches('/').count().min(3) as u8;
                items.push(Item::new(&shown, Kind::Node, detail, FIRST + depth).writes(text).found_by(rest));
            }
        }
        items
    }

    /// Path, name and whether `%` finds it, for each node of a scene and of the scenes in it.
    fn all_nodes(&self, scene: &str, depth: usize) -> Vec<(String, String, bool)> {
        const DEEPEST: usize = 8;
        let mut out: Vec<(String, String, bool)> = Vec::new();
        let Some(found) = self.world().project.scenes.get(scene).filter(|_| depth < DEEPEST) else { return out };
        for node in &found.nodes {
            if !out.iter().any(|(path, ..)| *path == node.path) {
                out.push((node.path.clone(), node.name.clone(), node.is_unique));
            }
            for (path, name, is_unique) in node.scene.iter().flat_map(|inner| self.all_nodes(inner, depth + 1)).skip(1) {
                let path = if node.path.is_empty() { path } else { format!("{}/{path}", node.path) };
                // `%` doesn't look into the scenes inside, only into the one it is built on.
                out.push((path, name, is_unique && node.path.is_empty()));
            }
        }
        out
    }
}

fn is_scene(path: &str) -> bool {
    path.ends_with(".tscn") || path.ends_with(".scn")
}

/// The path from one node to another: `HUD/Timer`, `../Door`.
fn below(from: &str, to: &str) -> Option<String> {
    let parts = |path: &str| path.split('/').filter(|p| !p.is_empty()).map(|p| p.to_string()).collect::<Vec<_>>();
    let (from, to) = (parts(from), parts(to));
    let same = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = from.len() - same;
    // Two steps up is still normal, more is a mess nobody wants suggested.
    (up <= 2).then(|| std::iter::repeat_n("..".to_string(), up).chain(to[same..].iter().cloned()).collect::<Vec<_>>().join("/"))
}
