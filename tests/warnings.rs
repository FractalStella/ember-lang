//! Every warning in the table of `spec/7-errors.md`, in its order. The names are the ones for `// ignore: name`.

mod common;
use common::expect;

const PLAYER: (&str, &str) = (
    "player.ember",
    "class Player : Node2D

int health = 100;

void heal(int amount) => health += amount;
",
);

/// Checks what stands in a class on a Node3D, next to the class Player.
fn expect_in_class(body: &str) {
    expect(&[PLAYER, ("test.ember", &format!("class Test : Node3D\n{body}"))]);
}

fn expect_in_function(lines: &str) {
    expect_in_class(&format!("void test(Player player) {{\n{lines}\n}}"));
}

#[test]
fn may_be_gone() {
    expect_in_class(
        "Player? target;\nvoid test() {\ntarget = null;\ncheck target != null;\nawait 1s;\ntarget.heal(5);  //? may_be_gone: target may be gone by now\n}",
    );
    expect_in_function("await 1s;\nplayer.heal(5);");
    expect_in_function("await 1s;\nif (is_instance_valid(player)) player.heal(5);");
}

#[test]
fn just_destroyed() {
    expect_in_function("player.queue_free();\nplayer.heal(5);  //? just_destroyed: player was just destroyed");
}

#[test]
fn whole_division() {
    expect_in_function(
        "print(5 / 2);  //? whole_division: 5 / 2 loses what's after the dot\nprint(6 / 2);\nprint(5.0 / 2);\nplayer.heal(1);",
    );
}

#[test]
fn unused() {
    expect_in_function("int extra = 5;  //? unused: nobody uses extra\nplayer.heal(1);");
    expect_in_class("void test(int amount) => print(1);  //? unused: nobody uses amount");
    expect_in_class("private int heat = 0;  //? unused: nobody uses heat");
    expect_in_class("private void cool() => print(1);  //? unused: nobody uses cool");
    expect_in_class("signal died;  //? unused: nobody uses died");
    let item = ("item.ember", "namespace Shop\n\nclass Item : Node");
    expect(&[item, ("test.ember", "using Shop;  //? unused: nothing here uses Shop\n\nclass Test : Node")]);
}

#[test]
fn unreachable() {
    expect_in_function("player.heal(1);\nreturn;\nprint(1);  //? unreachable: this never runs");
    expect_in_class("state Idle {\nvoid enter() {\ngo Idle;\nprint(1);  //? unreachable: this never runs\n}\n}");
}

#[test]
fn never_filled() {
    expect_in_class("late Player player;  //? never_filled: nothing ever fills player\nvoid test() => player.heal(1);");
}

#[test]
fn ignored_error() {
    expect_in_class(
        "void test(Image image) {\nimage.save_png(\"a.png\");  //? ignored_error: save_png can fail, and nobody looks\nimage.save_png(\"b.png\");  // ignore: ignored_error\n}",
    );
}

#[test]
fn ignored_value() {
    expect_in_class("void test(int[] list) {\nlist.size();  //? ignored_value: nobody uses what size gives\n}");
}

#[test]
fn near_callback() {
    expect_in_class(
        "void phisics_process(float delta) => rotate_y(delta);  //? near_callback: phisics_process is close to physics_process, and Godot won't call it",
    );
}

#[test]
fn no_base_call() {
    let unit = ("unit.ember", "class Unit : Node\nvoid ready() => print(1);");
    expect(&[
        unit,
        (
            "tank.ember",
            "class Tank : Unit\noverride void ready() => print(2);  //? no_base_call: this skips ready() of Unit: call base.ready()",
        ),
    ]);
    expect(&[unit, ("tank.ember", "class Tank : Unit\noverride void ready() {\nbase.ready();\nprint(2);\n}")]);
}

#[test]
fn needs_ready() {
    expect_in_class("Vector3 start = global_position;  //? needs_ready: global_position isn't known yet: add [OnReady]");
    expect_in_class(
        "[Export] int max_health = 5;\nint health = max_health;  //? needs_ready: max_health isn't filled in yet: add [OnReady]",
    );
    expect_in_class("[Export] int max_health = 5;\n[OnReady] int health = max_health;");
}

#[test]
fn list_changed() {
    expect_in_class(
        "void test(int[] list) {\nfor (int i in list) {\nif (i > 5) list.erase(i);  //? list_changed: this changes list while going through it\n}\n}",
    );
}

#[test]
fn out_of_limits() {
    expect_in_class(
        "float fuel = 5.0 stays 0.0 to 100.0;\nvoid fill() => fuel = 300.0;  //? out_of_limits: fuel stays 0 to 100, so this becomes 100",
    );
}

#[test]
fn every_frame() {
    expect_in_class(
        "void process(float delta) {\nrotate_y(delta);\nafter 1s print(1);  //? every_frame: process() runs every frame, so this after starts again each time\n}",
    );
    expect_in_class(
        "void process(float delta) => await 1s;  //? every_frame: process() runs every frame, so this await starts again each time | unused: nobody uses delta",
    );
}

/// Inside an `if` a tween or a wait has its own moment.
#[test]
fn every_frame_only_directly() {
    expect_in_class(
        "void process(float delta) {\nrotate_y(delta);\nif (position.y < 0.0) {\nafter 1s print(1);\ntween position.y to 1.0 in 1s;\n}\n}",
    );
}

#[test]
fn given_parameters() {
    expect(&[
        ("item.ember", "abstract class Item : Node\nabstract void use(int amount);"),
        ("lamp.ember", "class Lamp : Item\noverride void use(int amount) => print(1);"),
        ("usable.ember", "interface Usable\nvoid touch(int amount);"),
        ("door.ember", "class Door : Node, Usable\nvoid touch(int amount) => print(1);"),
    ]);
}

/// Resources that the engine holds are often empty, and their type doesn't say so.
#[test]
fn engine_resources_may_be_empty() {
    expect_in_class(
        "void test(WorldEnvironment world) {\nEnvironment found = world.environment else return;\nprint(found.sky?.sky_material);\n}",
    );
}

#[test]
fn engine_properties_know_their_enum() {
    expect_in_class(
        "Input.MouseMode before = Input.MOUSE_MODE_VISIBLE;\nvoid test() {\nbefore = Input.mouse_mode;\nInput.mouse_mode = Input.MOUSE_MODE_HIDDEN;\nInput.mouse_mode = before;\n}",
    );
}

#[test]
fn slow_find() {
    expect_in_class(
        "void process(float delta) {\nCamera3D camera = find(Camera3D) else return;  //? slow_find: find(Camera3D) looks at every node, each frame\ncamera.rotate_y(delta);\n}",
    );
}

#[test]
fn no_first_state() {
    expect_in_class("state Idle {  //? no_first_state: nothing ever goes to a state: write go in ready()\nvoid enter() => print(1);\n}");
}

#[test]
fn endless_loop() {
    expect_in_function("while (true) player.heal(1);  //? endless_loop: this loop never ends, and the game hangs");
    expect_in_function("while (true) {\nplayer.heal(1);\nawait 1s;\nif (not is_instance_valid(player)) return;\n}");
}

#[test]
fn same_name() {
    expect_in_class(
        "int health = 5;\nvoid test() {\nint health = 3;  //? same_name: health hides the field with the same name\nprint(health);\n}",
    );
}

#[test]
fn always_true() {
    expect_in_function("check player is Player;  //? always_true: player already is a Player\nplayer.heal(1);");
    expect_in_function("if (true) player.heal(1);  //? always_true: this is always true");
}

#[test]
fn unsure_check() {
    expect(&[
        PLAYER,
        ("other.gd", "class_name Other extends Node\nfunc works() -> bool:\n\treturn true"),
        (
            "test.ember",
            "class Test : Node\nvoid test(Other other) {\ncheck other.works();  //? unsure_check: other.works may change something, and check isn't in the exported game\n}",
        ),
    ]);
}

#[test]
fn unclear_var() {
    expect_in_class("int count() => 5;\nvoid test() {\nvar total = count();  //? unclear_var: write the type: int total\nprint(total);\n}");
    expect_in_class("void test() {\nvar player = new Player();\nadd_child(player);\n}");
}

#[test]
fn empty_when_created() {
    let scene = "[gd_scene format=3]\n\n[ext_resource type=\"Script\" path=\"res://gun.ember\" id=\"1\"]\n\n[node name=\"Gun\" type=\"Node\"]\nscript = ExtResource(\"1\")\n";
    let gun = "class Gun : Node\n[Export] PackedScene bullet;\nvoid shoot() => add_child(bullet.instantiate());";
    expect(&[
        ("gun.tscn", scene),
        ("gun.ember", gun),
        (
            "test.ember",
            "class Test : Node\nvoid test() {\nGun gun = load(\"res://gun.tscn\").instantiate();  //? empty_when_created: gun.tscn: Gun has no bullet\nadd_child(gun);\n}",
        ),
    ]);
    let level = "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://gun.tscn\" id=\"1\"]\n\n[node name=\"Level\" type=\"Node\"]\ngun = ExtResource(\"1\")\n";
    let made = gun.replace("bullet;", "bullet;  //? empty_when_created: gun.tscn: Gun has no bullet");
    expect(&[("gun.tscn", scene), ("gun.ember", &made), ("level.tscn", level)]);
    let placed = level
        .replace("gun = ExtResource(\"1\")", "\n[node name=\"Gun\" parent=\".\" instance=ExtResource(\"1\")]\nbullet = ExtResource(\"2\")");
    expect(&[("gun.tscn", scene), ("gun.ember", gun), ("level.tscn", &placed)]);
}

/// Its parameters show that it isn't meant as `ready`.
#[test]
fn near_callback_of_another_shape() {
    expect(&[(
        "test.ember",
        "class Test : Node\nint[] read(int night) => [night];\nvoid redy() => print(read(1));  //? near_callback: redy is close to ready, and Godot won't call it",
    )]);
}

#[test]
fn emit_as_a_value() {
    expect_in_class(
        "signal picked(int which);\nvoid test(Button button) {\nbutton.pressed.connect(picked.emit.bind(2));\nbutton.toggled.connect(on => picked.emit(on ? 1 : 0));\nbutton.pressed.connect(picked.emit);  //! picked.emit needs value 1, but pressed sends nothing\n}",
    );
}
