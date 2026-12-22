//! The editor asks about code while it is being written: no half of a script may stop the compiler.

use ember::check;
use ember::godot::Godot;
use ember::parser;
use ember::project::Project;
use std::path::{Path, PathBuf};

const SCRIPTS: [(&str, &str); 4] =
    [("coin_zombie", "coin.ember"), ("coin_zombie", "zombie.ember"), ("behaviour", "states.ember"), ("behaviour", "classes.ember")];

fn game(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/games").join(name)
}

fn script(game_name: &str, file: &str) -> String {
    std::fs::read_to_string(game(game_name).join(file)).unwrap()
}

#[test]
fn cut_off_anywhere() {
    for (game, file) in SCRIPTS {
        let text = script(game, file);
        for (i, _) in text.char_indices() {
            parser::parse(&text[..i]);
            parser::parse(&text[i..]);
        }
    }
}

/// With one word or sign missing, or something extra, the whole project still gets checked.
fn one_piece_wrong(game_name: &str, file: &str) {
    const PLACES: usize = 100;
    let godot = Godot::load();
    let text = script(game_name, file);
    let mut project = Project::load(&game(game_name)).unwrap();
    let pieces = pieces(&text);
    for (start, end) in pieces.iter().step_by((pieces.len() / PLACES).max(1)) {
        for wrong in ["", "{", ")", "\"", "."] {
            project.add(file, format!("{}{wrong}{}", &text[..*start], &text[*end..]));
            check::check(&project, &godot);
        }
    }
}

#[test]
fn coin_with_one_piece_wrong() {
    one_piece_wrong("coin_zombie", "coin.ember");
}

#[test]
fn zombie_with_one_piece_wrong() {
    one_piece_wrong("coin_zombie", "zombie.ember");
}

#[test]
fn states_with_one_piece_wrong() {
    one_piece_wrong("behaviour", "states.ember");
}

#[test]
fn classes_with_one_piece_wrong() {
    one_piece_wrong("behaviour", "classes.ember");
}

/// Where each word and each sign starts and ends.
fn pieces(text: &str) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut in_word = false;
    for (i, c) in text.char_indices() {
        let is_word = c.is_alphanumeric() || c == '_';
        match out.last_mut() {
            Some(last) if is_word && in_word => last.1 = i + c.len_utf8(),
            _ if c.is_whitespace() => {}
            _ => out.push((i, i + c.len_utf8())),
        }
        in_word = is_word;
    }
    out
}
