use crate::{ask, shown};
use ember::editor::find::{Rename, Target, apply};
use std::collections::BTreeMap;

const DOOR: &str = "namespace Game

/// Opens when someone is close.
class Door : Node3D, IUsable

signal opened(Node3D by);

int times = 0;

void use(int force) {
    times += force;
    opened.emit(this);
}
";

const SAFE: &str = "namespace Game

class SafeDoor : Door

override void use(int force) {
    base.use(force: force);
}

interface IUsable {
    void use(int force);
}
";

const GDSCRIPT: &str = "class_name Robber
extends Node3D

var target: Door
var anything

## Opens it.
func rob(door: Door, unknown) -> void:
\tdoor.use(3)
\ttarget.times = 2
\tunknown.use(1)
\tanything.times += 1
\tvar safe := SafeDoor.new()
\tsafe.use(1)
\tprint(\"use\", safe.name)
";

const SCENE: &str = r#"[gd_scene load_steps=4 format=3]

[ext_resource type="Script" path="res://door.ember" id="1_a"]

[sub_resource type="Animation" id="Animation_1"]
tracks/0/type = "value"
tracks/0/path = NodePath("Door:times")
tracks/1/type = "method"
tracks/1/path = NodePath("Door")
tracks/1/keys = {
"times": PackedFloat32Array(0),
"values": [{
"args": [1],
"method": &"use"
}]
}

[node name="House" type="Node3D"]

[node name="Door" type="Node3D" parent="."]
script = ExtResource("1_a")
times = 5

[node name="AnimationPlayer" type="AnimationPlayer" parent="."]

[connection signal="opened" from="Door" to="Door" method="use"]
"#;

const FILES: [(&str, &str); 4] = [("door.ember", DOOR), ("safe_door.ember", SAFE), ("robber.gd", GDSCRIPT), ("house.tscn", SCENE)];

/// The project with one more file, that has the cursor.
fn with(user: &str) -> Vec<(&str, &str)> {
    let mut files = FILES.to_vec();
    files.push(("user.ember", user));
    files
}

fn definition(files: &[(&str, &str)]) -> Vec<String> {
    ask(files, |view, path, at| {
        let targets = view.definition(path, at).into_iter();
        targets
            .map(|t| match t {
                Target::Spot(spot) => shown(view, &spot),
                Target::Godot(page) => format!("godot {page}"),
                Target::Help(word) => format!("help {word}"),
            })
            .collect()
    })
}

fn in_function(line: &str) -> Vec<String> {
    definition(&with(&format!(
        "using Game;\n\nclass User : Node3D\n\nfloat speed = 1.0;\n\nvoid go_on(Door door, Node[] all) {{\n    {line}\n}}\n"
    )))
}

#[test]
fn definitions() {
    assert_eq!(in_function("door.u‸se(1);"), ["door.ember:10 use"]);
    assert_eq!(in_function("do‸or.use(1);"), ["user.ember:7 door"]);
    assert_eq!(in_function("print(spee‸d);"), ["user.ember:5 speed"]);
    assert_eq!(in_function("Do‸or? other = null;"), ["door.ember:4 Door"]);
    assert_eq!(in_function("door.opened.emit(door); door.open‸ed.emit(door);"), ["door.ember:6 opened"]);
    assert_eq!(in_function("Rob‸ber? r = null;"), ["robber.gd:1 Robber"]);
    assert_eq!(in_function("Robber r = new Robber(); r.ro‸b(door, 1);"), ["robber.gd:8 rob"]);
}

#[test]
fn definitions_of_godot_and_ember() {
    assert_eq!(in_function("add_chi‸ld(door);"), ["godot Node.add_child"]);
    assert_eq!(in_function("No‸de3D? n = null;"), ["godot Node3D"]);
    assert_eq!(in_function("print(posi‸tion.x);"), ["godot Node3D.position"]);
    assert_eq!(in_function("print(position.len‸gth());"), ["godot Vector3.length"]);
    assert_eq!(in_function("pri‸nt(1);"), ["godot @GlobalScope.print"]);
    assert_eq!(in_function("print(all.wh‸ere(e => true));"), ["godot Array.filter"]);
    assert_eq!(in_function("print(all.fi‸rst());"), ["help first"]);
    assert_eq!(in_function("aft‸er 1s print(1);"), ["help after"]);
    assert_eq!(definition(&with("class User : Node\n\nvoid rea‸dy() { }\n")), ["godot Node._ready"]);
}

#[test]
fn between_scenes_and_scripts() {
    // From the scene to the script...
    let scene = |from: &str, to: &str| {
        let text = SCENE.replacen(from, to, 1);
        let mut files = FILES.to_vec();
        files[3] = ("house.tscn", &text);
        definition(&files)
    };
    assert_eq!(scene("res://door.ember", "res://do‸or.ember"), ["door.ember:1 "]);
    assert_eq!(scene("times = 5", "tim‸es = 5"), ["door.ember:8 times"]);
    assert_eq!(scene("signal=\"opened", "signal=\"open‸ed"), ["door.ember:6 opened"]);
    // ...and back.
    let door = DOOR.replace("times += force", "print($../Anim‸ationPlayer)");
    let mut files = FILES.to_vec();
    files[0] = ("door.ember", &door);
    assert_eq!(definition(&files), ["house.tscn:24 AnimationPlayer"]);
}

#[test]
fn references_everywhere() {
    let found = |files: &[(&str, &str)]| -> Vec<String> {
        ask(files, |view, path, at| {
            let thing = view.named_at(path, at).expect("the cursor is on a name").thing.clone();
            view.references(&thing, true).iter().map(|s| shown(view, s)).collect()
        })
    };
    let user = "using Game;\n\nclass User : Node\n\nvoid run(Door door, IUsable thing) {\n    door.us‸e(1);\n    thing.use(2);\n    door.times = 3;\n}\n";
    assert_eq!(
        found(&with(user)),
        [
            "door.ember:10 use",
            "house.tscn:14 use",
            "house.tscn:26 use",
            "robber.gd:9 use",
            "robber.gd:14 use",
            "safe_door.ember:5 use",
            "safe_door.ember:6 use",
            "safe_door.ember:10 use",
            "user.ember:6 use",
            "user.ember:7 use",
        ]
    );
    let times = found(&with(&user.replace('‸', "").replace("times", "tim‸es")));
    assert_eq!(
        times,
        [
            "door.ember:8 times",
            "door.ember:11 times",
            "house.tscn:7 times",
            "house.tscn:22 times",
            "robber.gd:10 times",
            "user.ember:8 times"
        ]
    );
    let door = found(&with("using Game;\n\nclass User : Node\n\nDo‸or? door;\n"));
    assert!(door.contains(&"robber.gd:4 Door".to_string()) && door.contains(&"safe_door.ember:3 Door".to_string()), "{door:?}");
    assert!(door.contains(&"house.tscn:3 res://door.ember".to_string()), "{door:?}");
}

/// The files a rename changes, and how many places it isn't sure about.
fn rename(files: &[(&str, &str)], new: &str) -> Result<(BTreeMap<String, String>, usize), String> {
    ask(files, |view, path, at| {
        let Rename { sure, unsure } = view.rename(path, at, new)?;
        let changed = sure.iter().map(|(path, edits)| (path.clone(), apply(view.text(path).unwrap(), edits))).collect();
        Ok((changed, unsure.values().flatten().count()))
    })
}

#[test]
fn rename_changes_everything() {
    let user = "using Game;\n\nclass User : Node\n\nvoid run(Door door) => door.us‸e(1);\n";
    let (files, unsure) = rename(&with(user), "push").unwrap();
    assert!(files["res://user.ember"].contains("door.push(1)"));
    assert!(files["res://safe_door.ember"].contains("override void push(int force)"));
    assert!(files["res://safe_door.ember"].contains("base.push(force: force)"));
    assert!(files["res://safe_door.ember"].contains("    void push(int force);"));
    assert!(files["res://robber.gd"].contains("door.push(3)") && files["res://robber.gd"].contains("unknown.use(1)"));
    assert!(files["res://house.tscn"].contains("method=\"push\"") && files["res://house.tscn"].contains("&\"push\""));
    // `unknown.use(1)` and the text "use"
    assert_eq!(unsure, 2);
}

#[test]
fn rename_of_a_class_and_a_parameter() {
    let (files, _) = rename(&with("using Game;\n\nclass User : Node\n\nDo‸or? door;\n"), "Gate").unwrap();
    assert!(files["res://robber.gd"].contains("var target: Gate"));
    assert!(files["res://door.ember"].contains("class Gate : Node3D"));
    assert!(!files.contains_key("res://house.tscn"));
    let door = DOOR.replace("use(int force)", "use(int for‸ce)");
    let mut all = FILES.to_vec();
    all[0] = ("door.ember", &door);
    let (files, unsure) = rename(&all, "power").unwrap();
    assert!(files["res://door.ember"].contains("times += power;"));
    assert!(files["res://safe_door.ember"].contains("base.use(power: force)"));
    assert_eq!(unsure, 0);
}

#[test]
fn rename_of_states() {
    let guard = "class Guard : Node\n\nvoid ready() => go Id‸le;\n\nstate Idle {\n    int seen = 0;\n    void process() => seen++;\n}\n\nbool is_idle() => state == Idle;\n";
    let (files, _) = rename(&[("guard.ember", guard)], "Asleep").unwrap();
    let text = &files["res://guard.ember"];
    assert_eq!((text.matches("Asleep").count(), text.matches("Idle").count()), (3, 0));
}

#[test]
fn rename_says_no() {
    let refuse = |line: &str, new: &str| {
        rename(&with(&format!("using Game;\n\nclass User : Node3D\n\nint speed = 1;\n\nvoid run(Door door) {{\n    int taken = 0;\n    {line}\n    print(taken);\n}}\n")), new).unwrap_err()
    };
    assert_eq!(refuse("add_ch‸ild(door);", "x"), "add_child is Godot's");
    assert_eq!(refuse("print(spe‸ed);", "if"), "if can't be a name, Ember uses it");
    assert_eq!(refuse("print(spe‸ed);", "1x"), "\"1x\" can't be a name");
    assert_eq!(refuse("do‸or.use(1);", "taken"), "that would break user.ember: taken already exists here");
    assert_eq!(refuse("door.us‸e(1);", "times"), "that would break door.ember: times already exists in Door");
    let ready = rename(&[("a.ember", "class A : Node\n\nvoid rea‸dy() { }\n")], "start").unwrap_err();
    assert_eq!(ready, "ready is called by this name, so it can't have another one");
}
