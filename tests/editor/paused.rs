//! The debugger's view of a script, in Ember's words.

use super::{GODOT, ask};
use ember::check;
use ember::editor::paused::Frame;
use ember::emit;
use ember::project::Project;
use std::path::Path;

const ROBOT: &str = include_str!("../games/stepping/robot.ember");

fn frame(line: u32, function: &str) -> Frame {
    Frame { path: "res://robot.ember".into(), line, function: function.into() }
}

fn line(text: &str) -> u32 {
    ROBOT.lines().position(|l| l.contains(text)).unwrap_or_else(|| panic!("no {text}")) as u32 + 1
}

/// Each group as `title: type name = value`
fn variables(line: u32, function: &str, given: &[(&str, &str)]) -> Vec<String> {
    let given: Vec<(String, String)> = given.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
    let groups = ask(&[("robot.ember", ROBOT)], |view, _, _| view.variables(&frame(line, function), &given));
    let mut out = Vec::new();
    for group in groups {
        for v in group.variables {
            let (value, inside) = (v.value.map(|v| format!(" = {v}")), v.inside.map(|i| format!(" in .{i}")));
            out.push(format!("{}: {} {}{}{}", group.title, v.ty, v.name, value.unwrap_or_default(), inside.unwrap_or_default()));
        }
    }
    out
}

/// The lines of a compiled script that run something of the user's: `  12  	hits = (hits + 1)`, with a dot when it isn't.
fn steps(text: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for line in text.lines().filter(|l| l.as_bytes().get(4) == Some(&b' ')) {
        let (number, code) = (line[..4].trim().parse().unwrap(), &line[6..]);
        let is_member = !code.starts_with('\t');
        let runs = if code.contains("var ") { code.contains("= ") } else { !is_member && !code.trim().starts_with(')') };
        if runs {
            out.push(number);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The lines the editor offers are those the compiled script can stop on.
#[test]
fn lines_are_those_of_the_compiled_script() {
    for game in ["stepping", "coin_zombie", "behaviour", "csharp", "faults"] {
        let project = Project::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/games").join(game)).unwrap();
        GODOT.with(|godot| {
            let checked = check::check(&project, godot);
            let view = ember::editor::View::new(&checked);
            for (file, source) in project.sources.iter().enumerate() {
                let offered = view.lines_to_pause(file);
                let compiled = steps(&emit::readable(&emit::text(&checked, file, false)));
                assert_eq!(offered, compiled, "{game} {}", source.path);
            }
        });
    }
}

#[test]
fn a_breakpoint_goes_to_the_next_line_of_the_function() {
    let at = |text: &str| ask(&[("robot.ember", ROBOT)], |view, _, _| view.breakpoint(0, line(text)));
    assert_eq!(at("void press"), Some(line("hits += times")));
    assert_eq!(at("int[] list"), Some(line("int[] list")));
    assert_eq!(at("when $Button"), Some(line("when $Button")));
    assert_eq!(at("class Robot"), None);
}

#[test]
fn calls_have_the_names_that_were_written() {
    let calls = |frames: &[Frame]| ask(&[("robot.ember", ROBOT)], |view, _, _| view.calls(frames));
    let frames = [
        frame(line("int left"), "__Awake_enter"),
        frame(1, "__enter"),
        frame(1, "__go"),
        frame(line("go Awake"), "_ready"),
        frame(line("when $Button"), "<anonymous lambda>"),
        frame(line("after 0.05s"), "<anonymous lambda>"),
        Frame { path: "res://.godot/ember/runtime.gd".into(), line: 210, function: "_tick".into() },
        Frame { path: "res://old.gd".into(), line: 3, function: "_ready".into() },
    ];
    let names: Vec<String> = calls(&frames).into_iter().map(|n| n.unwrap_or("-".into())).collect();
    assert_eq!(names, ["Awake.enter", "-", "-", "ready", "when $Button.pressed", "after 0.05s", "-", "_ready"]);
}

#[test]
fn variables_have_their_types_and_state() {
    let given = [
        ("self", ""),
        ("__here", "1"),
        ("left", ""),
        ("__clock", ""),
        ("power", "15"),
        ("state", "1"),
        ("__Awake_seen", "7"),
        ("@counter_pos", "0"),
    ];
    let found = variables(line("await 0.1s"), "__Awake_enter", &given);
    let wanted = [
        "Awake.enter: Robot this",
        "Awake.enter: int left in .v",
        "state Awake: int seen",
        "Robot: int power",
        "Robot: state state = Awake",
    ];
    assert_eq!(found, wanted);
    assert_eq!(variables(line("print("), "wake_up", &[("name", "")]), ["wake_up: string name"]);
}

#[test]
fn numbers_of_enums_have_names() {
    let robot = "enum Mood { Calm, Angry = 5, Wild }\n\nMood mood = Mood.Calm;\n\nvoid ready() {\n    print(mood);‸\n}\n";
    let robot = format!("class Robot : Node\n\n{robot}");
    // Another class can have an enum that looks the same.
    let shop = "class Shop : Node\n\nenum Mood { Open, Busy = 6, Closed }\nMood mood = Mood.Open;\n";
    let groups = ask(&[("robot.ember", &robot), ("shop.ember", shop)], |view, _, _| {
        view.variables(&frame(8, "_ready"), &[("mood".into(), "6".into())])
    });
    assert_eq!(groups[0].variables[0].value.as_deref(), Some("Wild"));
    assert_eq!(groups[0].variables[0].ty, "Robot.Mood");
}

/// A value asked for while the game is paused, as the engine's debugger gets it.
#[test]
fn values_are_worked_out_in_ember() {
    let asked = |at: &str, text: &str| {
        ask(&[("robot.ember", ROBOT)], |view, _, _| view.evaluate(&frame(line(at), ""), text)).unwrap_or_else(|why| format!("! {why}"))
    };
    let places = [
        ("power += n", "n + power", "(n + power)"),
        ("power += n", "$\"{power} left\"", "(str(power) + \" left\")"),
        ("power += n", "list.where(x => x > 1)", "! this takes more than one step: ask for a part of it"),
        ("hits += times", "times * 2;", "(times * 2)"),
        ("void enter() => get_tree", "hits", "hits"),
        ("go Asleep", "left == 2", "(left.v == 2)"),
        ("go Asleep", "seen + 1", "(__Awake_seen + 1)"),
        ("go Asleep", "state == Awake", "(state == 1)"),
        ("print(\"awake", "powr", "! there is no \"powr\" here, did you mean pow?"),
        ("print(\"awake", "name.length() > 2 ? name : \"-\"", "! this takes more than one step: ask for a part of it"),
    ];
    for (at, text, wanted) in places {
        assert_eq!(asked(at, text), wanted, "{text}");
    }
}
