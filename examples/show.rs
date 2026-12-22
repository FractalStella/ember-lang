//! For working on the compiler: prints the GDScript made of a file. `cargo run --example show <folder> <part of the path> [export]`

use std::path::Path;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let project = ember::project::Project::load(Path::new(&arguments[0])).expect("the folder is a Godot project");
    let godot = ember::godot::Godot::load();
    let checked = ember::check::check(&project, &godot);
    for (file, source) in project.sources.iter().enumerate().filter(|(_, s)| s.path.contains(&arguments[1])) {
        println!("# {}", source.path);
        println!("{}", ember::emit::readable(&ember::emit::text(&checked, file, arguments.len() > 2)));
    }
}
