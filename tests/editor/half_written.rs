//! Questions come while code is being written: none may stop the editor side, whatever is missing.

use super::GODOT;
use ember::check;
use ember::editor::{Edit, View};
use ember::project::Project;
use ember::source::Span;
use std::path::Path;

/// Asks everything there is about one place.
fn everything(view: &View, path: &str, at: u32) {
    view.suggest(path, at);
    view.tooltip(path, at);
    view.call_help(path, at);
    view.definition(path, at);
    if let Some(named) = view.named_at(path, at) {
        view.references(&named.thing.clone(), true);
    }
    // Trying out a rename checks the project again: only whether it can is asked here.
    _ = view.can_rename(path, at);
}

fn whole_file(view: &View, path: &str) {
    let file = view.file(path).unwrap();
    view.colours(file);
    view.outline(file);
    view.could_be_private(&[file]);
    view.tidy_usings(path);
    let end = view.text(path).unwrap().len() as u32;
    view.fixes(path, Span { start: 0, end });
    let edits: Vec<Edit> = view.format(file, None);
    assert!(edits.iter().all(|e| e.span.end <= end));
}

/// The script is cut off at some places, as if it was just typed until there, and has a piece missing at others.
fn asks_while_typing(game: &str, script: &str, steps: usize) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/games").join(game);
    let text = std::fs::read_to_string(folder.join(script)).unwrap();
    let mut project = Project::load(&folder).unwrap();
    let path = format!("res://{script}");
    let places: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    for (i, at) in places.iter().enumerate().step_by((places.len() / steps).max(1)) {
        let after = places.get(i + 1 + i % 7).copied().unwrap_or(text.len());
        for typed in [text[..*at].to_string(), format!("{}{}", &text[..*at], &text[after..])] {
            project.add(script, typed.clone());
            GODOT.with(|godot| {
                let checked = check::check(&project, godot);
                let view = View::new(&checked);
                everything(&view, &path, *at as u32);
                whole_file(&view, &path);
            });
        }
    }
}

#[test]
fn coin() {
    asks_while_typing("coin_zombie", "coin.ember", 150);
}

#[test]
fn zombie() {
    asks_while_typing("coin_zombie", "zombie.ember", 150);
}

#[test]
fn states() {
    asks_while_typing("behaviour", "states.ember", 60);
}

#[test]
fn classes() {
    asks_while_typing("behaviour", "classes.ember", 60);
}

/// Every place of every script as it is.
#[test]
fn every_place() {
    for game in ["coin_zombie", "behaviour", "csharp"] {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/games").join(game);
        let project = Project::load(&folder).unwrap();
        GODOT.with(|godot| {
            let checked = check::check(&project, godot);
            let view = View::new(&checked);
            for source in &project.sources {
                let places = source.text.char_indices().map(|(i, _)| i).step_by(5);
                places.for_each(|at| everything(&view, &source.path, at as u32));
                whole_file(&view, &source.path);
            }
        });
    }
}

/// Odd ends of files, in Ember and in what is next to it.
#[test]
fn unfinished_files() {
    let deep = |open: &str| format!("func go():\n\tprint({}\n", open.repeat(5000));
    let scripts = ["\"\\", "\"\\u", "$\"\\", "$\"{\"\\", "$'", "'\\"].map(|end| format!("class A : Node\n\nstring s = {end}"));
    let others = ["func hit(", "func hit(a", "func (", "class_name", "enum {", "class X:"].map(|t| t.to_string());
    let others = others.into_iter().chain(["(", "[", "a[", "a.b(", "func(x = "].map(deep)).chain([format!("var a: {}", "A[".repeat(5000))]);
    let others: Vec<String> = others.collect();
    for (i, other) in others.iter().enumerate() {
        let script = &scripts[i % scripts.len()];
        let mut project = Project::default();
        project.add("a.ember", script.clone());
        project.add("b.gd", other.clone());
        project.add("c.gd", format!("class_name C\nextends Node\n{other}"));
        project.add("d.tscn", "[node name=\"A\" groups=[\"x\ntext = \"[".into());
        GODOT.with(|godot| {
            let checked = check::check(&project, godot);
            let view = View::new(&checked);
            everything(&view, "res://a.ember", script.len() as u32);
            whole_file(&view, "res://a.ember");
            assert_eq!(view.others().len(), 3);
        });
    }
}
