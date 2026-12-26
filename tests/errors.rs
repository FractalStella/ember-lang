//! Every error in the table of `spec/7-errors.md`, in its order.

mod common;
use common::expect;

/// Classes the snippets use.
const PLAYER: (&str, &str) = (
    "player.ember",
    "class Player : Node2D

int health = 100;

void heal(int amount) => health += amount;
void take_damage(int amount) => health -= amount;
",
);

/// Checks what stands in a class on a Node, next to the class Player.
fn expect_in_class(body: &str) {
    expect(&[PLAYER, ("test.ember", &format!("class Test : Node\n{body}"))]);
}

/// The same for the lines of a function.
fn expect_in_function(lines: &str) {
    expect_in_class(&format!("void test(Player player, int health) {{\n{lines}\n}}"));
}

const LEVEL: (&str, &str) = (
    "level_1.tscn",
    r#"[gd_scene format=3]

[ext_resource type="Script" path="res://test.ember" id="1"]

[node name="Level" type="Node"]
script = ExtResource("1")

[node name="Timer" type="Timer" parent="."]

[node name="Sprite" type="Sprite2D" parent="."]

[node name="Door" type="Area2D" parent="."]
"#,
);

/// The same for a class whose scene is known.
fn expect_in_scene(body: &str) {
    expect(&[PLAYER, LEVEL, ("test.ember", &format!("class Test : Node\n{body}"))]);
}

#[test]
fn unknown_function() {
    expect_in_function("player.refesh_hint();  //! Player has no function \"refesh_hint\"");
}

#[test]
fn wrong_type() {
    expect_in_function("int x = \"hi\";  //! x is an int, this is a string");
    expect_in_function("int x = 5.7;  //! x is an int, this is a float");
}

#[test]
fn missing_argument() {
    expect_in_function("player.take_damage();  //! take_damage needs amount");
}

#[test]
fn condition_that_is_no_bool() {
    expect_in_function("if (health) return;  //! a condition must be true or false, health is an int");
}

#[test]
fn null() {
    expect_in_class("Player? player;\nvoid test() => player.heal(10);  //! player can be null");
    expect_in_class("Player player;  //! player has no value: give it one, or use late or Player?");
}

#[test]
fn unchecked_types() {
    expect_in_function("Variant data = 5;\ndata.jump();  //! data could be anything: check its type first");
    expect_in_function("Player p = get_child(0);  //! this may not be a Player");
}

#[test]
fn nodes_of_the_scene() {
    expect_in_scene("void ready() {\nTimer t = $Timr;  //! level_1.tscn has no node \"Timr\"\n}");
    expect_in_scene("void ready() {\nTimer t = $Sprite;  //! $Sprite is a Sprite2D, not a Timer (level_1.tscn)\n}");
    expect_in_scene("when $Door.opend => queue_free();  //! Door has no signal \"opend\"");
}

#[test]
fn missing_file() {
    expect_in_function("var sound = load(\"res://hitt.wav\");  //! the file res://hitt.wav doesn't exist");
}

#[test]
fn empty_export() {
    expect_in_scene("[Export] PackedScene bullet_scene;  //! level_1.tscn: Test has no bullet_scene");
}

#[test]
fn signals() {
    let hit = "void on_hit(int amount) => print(amount);\n";
    let connect = "void test(Button button) => button.pressed.connect(on_hit);  //! on_hit needs amount, but pressed sends nothing";
    expect_in_class(&format!("{hit}{connect}"));
    expect_in_class("signal died;\nvoid test() => died.emit(5);  //! died sends nothing");
}

#[test]
fn value_on_every_path() {
    expect_in_class("bool f(int x) {  //! f must give a bool on every path\nif (x > 5) return true;\n}");
}

#[test]
fn switch_without_a_value() {
    let kinds = "enum Kind { Key, Food }\n";
    expect_in_class(&format!(
        "{kinds}void f(Kind kind) {{\nswitch (kind) {{  //! switch doesn't cover Kind.Food\nKind.Key => print(1);\n}}\n}}"
    ));
}

/// Godot's own list calls these ints. Their getters know the enum.
#[test]
fn engine_properties_are_enums() {
    expect_in_class("void f() => Input.mouse_mode = 2;  //! mouse_mode is an Input.MouseMode, this is an int");
    expect_in_class("void f() => Input.mouse_mode = Input.MOUSE_MODE_CAPTURED;");
}

#[test]
fn readonly_and_private() {
    expect_in_class("readonly int[] wheels = [1];\nvoid f() => wheels = [];  //! wheels is readonly");
    let car = ("car.ember", "class Car : Node\nprivate int heat = 0;\nvoid drive() => heat++;\nint warm() => heat;");
    expect(&[car, ("test.ember", "class Test : Node\nvoid f(Car car) => print(car.heat);  //! heat is private in Car")]);
}

#[test]
fn missing_override() {
    let child = "class Boss : Player\nvoid take_damage(int amount) => print(amount);  //! Player already has take_damage: write override";
    expect(&[PLAYER, ("boss.ember", child)]);
}

#[test]
fn broken_promise() {
    let interface = ("i_damageable.ember", "interface IDamageable {\nvoid take_damage(int amount);\n}");
    let class = "class Crate : Node, IDamageable  //! Crate must have take_damage, from IDamageable";
    expect(&[interface, ("crate.ember", class)]);
}

#[test]
fn new_abstract() {
    let weapon = ("weapon.ember", "abstract class Weapon : Node");
    expect(&[weapon, ("test.ember", "class Test : Node\nvoid f() => add_child(new Weapon());  //! Weapon is abstract")]);
}

#[test]
fn two_classes_with_one_name() {
    let first = ("items/item.ember", "class Item : Node");
    expect(&[first, ("thing.ember", "class Item : Node  //! Item already exists in items/item.ember")]);
}

#[test]
fn body_on_the_next_line() {
    expect_in_function("if (health > 0)\nplayer.heal(1);  //! use { } or put it on the same line");
}

#[test]
fn missing_await() {
    let score = "int await_score() {\nawait 1s;\nreturn 5;\n}\n";
    expect_in_class(&format!("{score}void test() {{\nint total = await_score();  //! await_score waits: write await\n}}"));
}

#[test]
fn states() {
    let chase = "state Chase {\nint shots = 0;\nvoid process(float delta) => shots++;\n}\n";
    expect_in_class(&format!("{chase}void f() {{\ngo Chase;\n}}\nvoid g() => shots = 0;  //! shots only exists in Chase"));
    expect_in_class(&format!("{chase}void f() {{\ngo Chaze;  //! Test has no state \"Chaze\"\n}}"));
    expect_in_class(&format!("{chase}bool f() {{\ngo Chase;  //! go can't leave a function that gives a value\n}}"));
    expect_in_class("state Chase {\nvoid exit() {\ngo Chase;  //! exit can't use go\n}\n}");
    expect_in_class("state Chase {\nvoid exit() {\nawait 1s;  //! exit can't use await\n}\n}");
}

#[test]
fn time() {
    expect_in_function("after 5 player.heal(1);  //! write 5s");
    expect_in_function("player.heal(1);\ncooldown 1s;  //! cooldown must be the first line");
    expect_in_class("bool f() {\ncooldown 1s;  //! cooldown needs an else here\nreturn true;\n}");
    expect_in_function("float left = 1.0;\ntween left to 0.0 in 1s;  //! tween needs a field, left is only in this function");
}

#[test]
fn check_and_stays() {
    expect_in_class(
        "bool take_damage(int amount) {\nqueue_free();\nreturn amount > 0;\n}\nvoid f() {\ncheck take_damage(5);  //! check can't change anything\n}",
    );
    expect_in_class("float fuel = 5.0 stays 10.0 to 0.0;  //! the first limit is higher than the second");
    expect_in_function("assert(health > 0);  //! use check");
}

#[test]
fn underscore() {
    expect_in_class("void _ready() => print(1);  //! ready has no underscore in Ember");
}

#[test]
fn a_line_that_cant_be_read_gives_one_error() {
    expect_in_function("if (health = 5) heal();  //! to compare, write ==");
    expect_in_function("Vector2 at = (1, 2);  //! ( ) holds one value: write Vector2(1, 2) or [1, 2]");
    expect_in_function("print(\"a\" \"b\");  //! ) is missing here");
    expect_in_function("switch (health) { case 1: print(1); break; }  //! leave out case, and write => instead of :");
    expect_in_function("    signal hurt(int amount);  //! signals stand in the class, not in a function");
    expect_in_function("yield return null;  //! use await");
}

#[test]
fn habits_from_other_languages() {
    expect_in_function(
        "Node? found = null;\nfound = get_node_or_null(\"Door\") else return;  //! else only goes with a new variable: make one here, then give it on",
    );
    expect_in_function("elif (health > 1) print(1);  //! use else if");
    expect_in_function("int whole = (int)3.5;  //! write int(...)");
    expect_in_function("GD.Print(health);  //! use print(...)");
    expect_in_function("try { print(1); }  //! use check or an if: a mistake never stops the game");
    expect_in_function("Vector2I? at = null;  //! there is no type \"Vector2I\", did you mean Vector2i?");
    expect_in_function("GetNode(\"Door\");  //! there is no \"GetNode\" here, did you mean get_node?");
    expect_in_function("int[] list = [1];\nlist.Add(2);  //! int[] has no \"Add\", did you mean append?");
    expect_in_function("print(Vector2.Zero);  //! Vector2 has no \"Zero\", did you mean ZERO?");
    expect_in_class("func go()  //! write void name() { }");
}

/// The script stands in no scene, so nobody knows what `$Menu` is. It is a node, though.
#[test]
fn a_node_in_no_scene_has_what_every_node_has() {
    expect_in_class("int f() => $Menu.get_children().of_type(Button).where(b => b.disabled).size();");
    expect_in_class("int f() => $Menu.get_children().where(n => n.name != \"x\").size();");
    expect_in_class("void f() => $Menu.text = \"Hello\";");
    // `?.` can leave the rest out, as it does on a node that is known.
    expect_in_class("string f() => $Door?.name ?? \"none\";");
    expect_in_class("string f() => $Door?.name;  //! $Door?.name can be null");
    expect_in_class("string f() => $Door?.get_parent().name;  //! $Door?.get_parent().name can be null");
    // The class of what a function gives is checked too.
    expect_in_class("Button f() => $Menu.get_child(0);  //! this may not be a Button");
}
