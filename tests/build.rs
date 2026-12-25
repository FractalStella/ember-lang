//! What a build leaves in a game's folder, and what it says about it.

use ember::godot::Godot;
use ember::project::Project;
use ember::{check, emit};
use std::fs;
use std::path::{Path, PathBuf};

/// A game in a folder of its own, gone with it.
struct Game(PathBuf);

impl Game {
    fn new(name: &str) -> Game {
        let folder = std::env::temp_dir().join(format!("ember-build-{name}-{}", std::process::id()));
        _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("game.kgame"), "").unwrap();
        Game(folder)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn build(&self) -> Vec<String> {
        let project = Project::load(&self.0).unwrap();
        let godot = Godot::load();
        let checked = check::check(&project, &godot);
        assert!(!checked.problems.has_errors());
        emit::build(&checked, &self.0).unwrap()
    }

    fn play(&self) -> PathBuf {
        self.0.join(".godot/ember/play")
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn only_changed_scripts_are_named() {
    let game = Game::new("changed");
    game.write("door.ember", "class Door : Node\nint a = 1;\n");
    game.write("lamp.ember", "class Lamp : Node\nint a = 1;\n");
    assert_eq!(game.build(), ["res://door.ember", "res://lamp.ember"]);
    assert!(game.build().is_empty());
    game.write("lamp.ember", "class Lamp : Node\nint a = 2;\n");
    assert_eq!(game.build(), ["res://lamp.ember"]);
}

#[test]
fn another_case_is_another_script() {
    let game = Game::new("case");
    game.write("Things/Door.ember", "class Door : Node\n");
    game.build();
    fs::rename(game.0.join("Things"), game.0.join("things")).unwrap();
    fs::rename(game.0.join("things/Door.ember"), game.0.join("things/door.ember")).unwrap();
    assert_eq!(game.build(), ["res://things/door.ember"]);
    assert_eq!(names(&game.play()), ["things"]);
    assert_eq!(names(&game.play().join("things")), ["door.ember.gdc"]);
}

#[cfg(unix)]
#[test]
fn a_link_is_not_followed() {
    let game = Game::new("link");
    game.write("door.ember", "class Door : Node\n");
    game.build();
    let other = Game::new("link-other");
    other.write("keep.txt", "mine");
    std::os::unix::fs::symlink(&other.0, game.play().join("elsewhere")).unwrap();
    game.build();
    assert_eq!(names(&other.0), ["game.kgame", "keep.txt"]);
    assert_eq!(names(&game.play()), ["door.ember.gdc"]);
}
