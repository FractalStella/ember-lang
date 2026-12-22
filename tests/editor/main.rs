//! What the editor gets for its questions. `‸` in a file is where the cursor is.

mod coloured;
mod find;
mod fixes;
mod format;
mod half_written;
mod look;
mod paused;
mod server;
mod suggest;

use ember::check;
use ember::editor::View;
use ember::godot::Godot;
use ember::project::Project;

thread_local! {
    static GODOT: Godot = Godot::load();
}

const CURSOR: char = '‸';

/// Asks about a project of these files, given as (path, text), with the file and place of the cursor.
fn ask<T>(files: &[(&str, &str)], question: impl FnOnce(&View, &str, u32) -> T) -> T {
    let mut project = Project::default();
    // Without a cursor, the question is about the first file.
    let mut cursor = (format!("res://{}", files[0].0), 0);
    for (path, text) in files {
        if let Some(at) = text.find(CURSOR) {
            cursor = (format!("res://{path}"), at as u32);
        }
        project.add(path, text.replace(CURSOR, ""));
    }
    GODOT.with(|godot| {
        let checked = check::check(&project, godot);
        question(&View::new(&checked), &cursor.0, cursor.1)
    })
}

/// The part of a file a span stands for, with its line: `door.ember:4 open`
fn shown(view: &View, spot: &ember::editor::Spot) -> String {
    let text = view.text(&spot.path).unwrap_or_default();
    let line = ember::source::Lines::of(text).line(spot.span.start);
    format!("{}:{line} {}", spot.path.trim_start_matches("res://"), spot.span.text(text))
}
