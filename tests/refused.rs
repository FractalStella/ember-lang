//! Mistakes that aren't in the table of the spec, but that Godot can't run either.

mod common;
use common::expect;

fn expect_in_class(body: &str) {
    expect(&[("test.ember", &format!("class Test : Node\n{body}"))]);
}

#[test]
fn a_node_is_no_signal() {
    expect_in_class("when $Button => print(1);  //! which signal? write when $Button.pressed");
}

#[test]
fn static_functions_have_no_scene() {
    expect_in_class("static void f() => print(find(Node));  //! a static function can't use find");
    expect_in_class("static void ready() => print(1);  //! ready can't be static: Godot calls it for each object");
}

#[test]
fn constants() {
    expect_in_class("const string A = $\"x{1 + 2}\";  //! A is const: its value must be known before the game runs");
    expect_in_class("const int[] L = [1];\nconst int A = L.size();  //! A is const: its value must be known before the game runs");
    expect_in_class("const int[] L = [1];\nvoid f() => L[0] = 5;  //! L is const");
    expect_in_class("const int[] L = [1];\nvoid f() => L.append(3);  //! L is const");
    expect_in_class("const int P = Q;  //! P needs itself for its own value\nconst int Q = P;  //! Q needs itself for its own value");
    expect_in_class("int n = m;  //! n needs itself for its own value\nint m = n;  //! m needs itself for its own value");
}

#[test]
fn default_values_that_depend_on_the_object() {
    let function = "int own = 5;\nvoid f(int a = own, int b = 0) => print(a + b);\n";
    expect_in_class(&format!("{function}void g() => f(b: 1);  //! give a a value too"));
    expect_in_class(&format!("{function}void g() => f();"));
}

#[test]
fn abstract_base() {
    let weapon = ("weapon.ember", "abstract class Weapon : Node\nabstract void attack();");
    let sword =
        "class Sword : Weapon\noverride void attack() => base.attack();  //! attack is abstract in Weapon, so there is nothing to call";
    expect(&[weapon, ("sword.ember", sword)]);
}

#[test]
fn main_class_on_a_small_one() {
    expect(&[("test.ember", "class Test : Inner  //! give Inner a file of its own to build this class on it\n\nclass Inner : Node { }")]);
}

#[test]
fn modifiers_and_tags() {
    expect_in_class("override int b = 1;  //! only a function can be override");
    expect_in_class("private protected int b = 1;  //! private or protected, not both");
    expect_in_class(
        "[Rpc(\"nope\")] void f() => print(1);  //! Rpc takes any_peer, authority, call_local, call_remote, reliable, unreliable, unreliable_ordered or a channel number",
    );
}

#[test]
fn types_and_functions_as_values() {
    expect_in_class("void f() => print($\"{int}\");  //! int is a type, not a value");
    expect_in_class("void f(int[] list) => print(list.first);  //! first isn't called: add ( )");
    expect_in_class("void f() => print(Vector2);  //! Vector2 is a type, not a value");
    expect_in_class("void f(Slider b) => b.value_changed.connect((float x) => print(x));  //! the type is known already: write only x");
}

#[test]
fn too_deep() {
    // The program gives itself this much memory too.
    let work = || {
        let nested = format!("class Test : Node\nint a = {}1{};", "(".repeat(20_000), ")".repeat(20_000));
        let long = format!("class Test : Node\nint a = 1{};", "+1".repeat(20_000));
        let chain = format!("class Test : Node\nvoid f(int a) {{\n{} print(1);\n}}", "if (a > 1) print(2); else ".repeat(20_000));
        for text in [nested, long, chain] {
            let problems = ember::parser::parse(&text).problems;
            assert!(problems.iter().any(|p| p.message == "this goes too deep: split it up"));
        }
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(work).unwrap().join().unwrap();
}

#[test]
fn allowed() {
    // `?.` looks for itself whether the target is still there.
    expect_in_class("Node3D? target;\nvoid f() {\ntarget = null;\ncheck target != null;\nawait 1s;\ntarget?.rotate_y(0.1);\n}");
    let base = "[gd_scene format=3]\n\n[node name=\"Base\" type=\"Node\"]\n\n[node name=\"Knob\" type=\"Button\" parent=\".\"]\nunique_name_in_owner = true\n";
    let level = "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://base.tscn\" id=\"1\"]\n[ext_resource type=\"Script\" path=\"res://test.ember\" id=\"2\"]\n\n[node name=\"Level\" instance=ExtResource(\"1\")]\nscript = ExtResource(\"2\")\n";
    expect(&[("base.tscn", base), ("level.tscn", level), ("test.ember", "class Test : Node\nvoid ready() => %Knob.hide();")]);
}

#[test]
fn types_of_small_functions() {
    expect_in_class("void f(Callable c) => c.call((int x, _) => print(x + 1));");
    expect_in_class("void f(Callable c) => c.call((_, x) => print(_));  //! there is no \"_\" here");
}

#[test]
fn names_that_are_close() {
    expect_in_class("void f(Vector2 v) => print(v.lenght());  //! Vector2 has no \"lenght\", did you mean length?");
    expect_in_class("void f(Node n) => n.queue_fre();  //! Node has no function \"queue_fre\", did you mean queue_free?");
}

/// Words from other languages say what to do instead of causing a row of other messages.
#[test]
fn words_of_other_languages() {
    expect_in_class("virtual void f() => print(1);  //! every function can be overridden already: leave virtual out");
    expect_in_class("async void f() => await 1s;  //! every function can use await already: leave async out");
}

/// What is being typed doesn't make the good line below it wrong.
#[test]
fn a_name_still_to_come() {
    expect_in_class("void f(Node n) {\n    n.  //! a name is missing after the dot\n    print(\"good\");\n}");
    expect_in_class("void f(Node n) {\n    n.get_parent().\n        queue_free();\n}");
}

#[test]
fn time_from_a_call() {
    expect_in_class(
        "float wait() => 1.0;\nvoid f() {\n    cooldown wait();  //! put the time in brackets: cooldown (wait(...))\n    cooldown_ok();\n}\nvoid cooldown_ok() {\n    cooldown (wait());\n}",
    );
}

#[test]
fn a_shared_node_that_is_no_autoload_yet_says_how_to_reach_it() {
    let game = ("game.ember", "class Game : Node\n\nint night = 1;\n");
    let here = "class Test : Node\nvoid test() => print(Game.night);  //! night belongs to each object: you need a Game to use it, or make Game an autoload\n";
    expect(&[game, ("test.ember", here)]);
    let body = ("body.ember", "class Body : Node2D\n\nint health = 1;\n");
    let here = "class Test : Node\nvoid test() => print(Body.health);  //! health belongs to each object: you need a Body to use it\n";
    expect(&[body, ("test.ember", here)]);
}
