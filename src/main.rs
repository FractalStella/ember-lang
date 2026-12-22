//! `ember check <game folder>`: every mistake in the project.
//! `ember build <game folder>`: the same, and writes the compiled scripts when there are no errors.

use ember::check::{self, Checked};
use ember::godot::Godot;
use ember::project::Project;
use ember::source::Level;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "\
ember check <game folder>   finds mistakes in every script
ember build <game folder>   finds mistakes, then compiles the scripts";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(|a| a.as_str()).collect();
    let (build, folder) = match words[..] {
        ["check", folder] => (false, folder),
        ["build", folder] => (true, folder),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };
    // Code inside code takes a lot of memory here, and Windows gives a program little of it.
    const MEMORY: usize = 64 << 20;
    let folder = PathBuf::from(folder);
    let work = std::thread::Builder::new().stack_size(MEMORY).spawn(move || run(&folder, build));
    match work
        .map_err(|e| e.to_string())
        .and_then(|w| w.join().unwrap_or_else(|_| Err("the compiler stopped: this is a bug in Ember".into())))
    {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

/// Gives false when the project has errors.
fn run(folder: &Path, build: bool) -> Result<bool, String> {
    let project = Project::load(folder)?;
    let godot = Godot::load();
    let checked = check::check(&project, &godot);
    show(&checked);
    if checked.problems.has_errors() {
        return Ok(false);
    }
    if build {
        ember::emit::build(&checked, folder)?;
    }
    Ok(true)
}

fn show(checked: &Checked) {
    let (mut errors, mut warnings) = (0, 0);
    for (source, problems) in checked.world.project.sources.iter().zip(&checked.problems.files) {
        for problem in problems {
            let level = match problem.level {
                Level::Error => {
                    errors += 1;
                    "error  "
                }
                Level::Warning(_) => {
                    warnings += 1;
                    "warning"
                }
            };
            let place = source.path.trim_start_matches("res://");
            println!("{place}:{}  {level}  {}", source.lines.line(problem.span.start), problem.message);
        }
    }
    println!("{} scripts, {errors} errors, {warnings} warnings", checked.world.project.sources.len());
}
