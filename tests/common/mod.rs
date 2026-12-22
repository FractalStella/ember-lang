//! Checks small projects written in the tests. What the compiler has to say about a line stands behind it:
//! `//! message` for an error, `//? name: message` for a warning, with ` | ` between two.

use ember::check;
use ember::godot::Godot;
use ember::project::Project;
use ember::source::Level;
thread_local! {
    static GODOT: Godot = Godot::load();
}

/// Every problem as `player.ember:3 //! message`. Warnings are left out when there are errors.
fn found(project: &Project, godot: &Godot) -> Vec<String> {
    let checked = check::check(project, godot);
    let mut out = Vec::new();
    for (source, problems) in project.sources.iter().zip(&checked.problems.files) {
        for problem in problems {
            let place = format!("{}:{}", source.short_name(), source.lines.line(problem.span.start));
            match &problem.level {
                Level::Error => out.push(format!("{place} //! {}", problem.message)),
                Level::Warning(_) if checked.problems.has_errors() => {}
                Level::Warning(name) => out.push(format!("{place} //? {name}: {}", problem.message)),
            }
        }
    }
    out.sort();
    out
}

fn wanted(files: &[(&str, &str)]) -> Vec<String> {
    let mut out = Vec::new();
    for (path, text) in files.iter().filter(|(path, _)| path.ends_with(".ember")) {
        for (i, line) in text.lines().enumerate() {
            for mark in ["//! ", "//? "] {
                if let Some((_, messages)) = line.split_once(mark) {
                    out.extend(messages.split(" | ").map(|m| format!("{path}:{} {mark}{m}", i + 1)));
                }
            }
        }
    }
    out.sort();
    out
}

/// Checks a project of these files, given as (path, text), against the marks in them.
pub fn expect(files: &[(&str, &str)]) {
    let mut project = Project::default();
    for (path, text) in files {
        project.add(path, text.to_string());
    }
    let (found, wanted) = (GODOT.with(|godot| found(&project, godot)), wanted(files));
    assert!(found == wanted, "\nfound:\n  {}\nwanted:\n  {}\n", found.join("\n  "), wanted.join("\n  "));
}
