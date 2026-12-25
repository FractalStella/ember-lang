use crate::ask;
use ember::editor::suggest::Item;

const LEVEL: &str = r#"[gd_scene load_steps=3 format=3]

[ext_resource type="Script" path="res://player.ember" id="1"]

[node name="Level" type="Node3D"]

[node name="Player" type="CharacterBody3D" parent="." groups=["heroes"]]
script = ExtResource("1")

[node name="HUD" type="Control" parent="Player"]

[node name="Timer" type="Timer" parent="Player/HUD"]

[node name="My Door" type="Area3D" parent="Player"]

[node name="Start" type="Button" parent="Player/HUD"]
unique_name_in_owner = true
"#;

const ITEM: &str = "namespace Game.Items

/// Something to carry.
class Item : Resource

int price = 1;
/// What it costs in this shop.
int cost(float factor, bool is_sale = false) => int(price * factor);
private int secret = 0;
enum Kind { Food, Key, Potion }
Kind kind = Kind.Food;

Item(string name, int price = 1) {
    this.price = price + name.length() + secret;
}
";

const PROJECT: &str = "config_version=5

[autoload]

Score=\"*res://score.ember\"

[input]

jump={
}
move_left={
}
";

fn suggest(player: &str) -> Vec<Item> {
    let files = [
        ("player.ember", player),
        ("level.tscn", LEVEL),
        ("item.ember", ITEM),
        ("project.godot", PROJECT),
        ("score.ember", "class Score : Node\n\nint points = 0;\nstring name_of(int place) => $\"{place}\";\n"),
        ("bullets/fire.tscn", "[gd_scene format=3]\n\n[node name=\"Fire\" type=\"Node3D\"]\n"),
    ];
    ask(&files, |view, path, at| view.suggest(path, at).1)
}

/// The names suggested in a function of `Player`.
fn in_code(line: &str) -> Vec<String> {
    labels(suggest(&format!("using Game.Items;\n\nclass Player : CharacterBody3D\n\nint health = 5;\n\nvoid ready() {{\n    {line}\n}}\n")))
}

fn labels(items: Vec<Item>) -> Vec<String> {
    items.into_iter().map(|i| i.label).collect()
}

#[track_caller]
fn has(found: &[String], wanted: &[&str]) {
    for name in wanted {
        assert!(found.iter().any(|f| f == name), "{name} isn't in {found:?}");
    }
}

#[track_caller]
fn has_not(found: &[String], unwanted: &[&str]) {
    for name in unwanted {
        assert!(!found.iter().any(|f| f == name), "{name} shouldn't be in {found:?}");
    }
}

/// The text one suggestion writes.
#[track_caller]
fn written(items: &[Item], label: &str) -> String {
    let found = items.iter().find(|i| i.label == label);
    found.unwrap_or_else(|| panic!("{label} isn't in {:?}", items.iter().map(|i| &i.label).collect::<Vec<_>>())).text.clone()
}

#[test]
fn members_after_a_dot() {
    let found = in_code("Item item = new Item(\"a\"); item.‸");
    has(&found, &["price", "cost", "kind", "resource_path"]);
    has_not(&found, &["secret", "Kind", "_init"]);
    assert_eq!(found[..3], ["cost", "kind", "price"]);
    has(&in_code("Item item = new Item(\"a\"); item.pr‸"), &["price"]);
    has(&in_code("this.‸"), &["health", "velocity", "move_and_slide"]);
    has(&in_code("Vector3 v = position; v.‸ int x = 1;"), &["x", "length", "normalized"]);
    has(&in_code("Item[] bag = []; bag.‸"), &["where", "order_by", "append", "size"]);
    has(&in_code("Item.‸"), &["Kind"]);
    has(&in_code("Vector3.‸"), &["ZERO", "UP"]);
    has(&in_code("print(Item.Kind.‸);"), &["Food", "Key", "Potion"]);
    has(&in_code("print($\"{health} {this.he‸}\");"), &["health"]);
    has(&in_code("Score.‸"), &["points", "name_of"]);
}

#[test]
fn null_gets_a_question_mark() {
    let items = suggest("using Game.Items;\n\nclass Player : Node\n\nItem? held;\n\nvoid ready() {\n    held.pr‸\n}\n");
    let price = items.iter().find(|i| i.label == "?.price").expect("price is suggested");
    assert_eq!((price.text.as_str(), price.filter.as_deref()), ("price", Some("price")));
    assert_eq!(price.edits[0].text, "?.");
    // Checked, so it can't be null any more.
    let items = suggest("using Game.Items;\n\nclass Player : Node\n\nItem? held;\n\nvoid ready() {\n    if (held != null) held.pr‸\n}\n");
    has(&labels(items), &["price"]);
}

#[test]
fn nodes_of_the_scene() {
    has(&in_code("$‸"), &["HUD", "HUD/Timer", "HUD/Start", "My Door"]);
    has(&in_code("$HUD/Ti‸"), &["HUD/Timer"]);
    has(&in_code("%‸"), &["Start"]);
    has(&in_code("%St‸"), &["Start"]);
    has_not(&in_code("int half = health %‸"), &["Start"]);
    let items = suggest("class Player : CharacterBody3D\n\nvoid ready() {\n    $‸\n}\n");
    assert_eq!(written(&items, "My Door"), "'My Door'");
    let items = suggest("class Player : CharacterBody3D\n\nvoid ready() {\n    $HUD/Ti‸\n}\n");
    assert_eq!(written(&items, "HUD/Timer"), "Timer");
}

#[test]
fn signals_after_when() {
    let items = suggest("class Player : CharacterBody3D\n\nwhen $'My Door'.‸\n");
    assert_eq!(written(&items, "body_entered"), "body_entered(body) { }");
    has_not(&labels(items), &["monitoring", "get_overlapping_bodies"]);
    let items = suggest("class Player : CharacterBody3D\n\nwhen %Start.pre‸\n");
    assert_eq!(written(&items, "pressed"), "pressed { }");
    let items = suggest("class Player : CharacterBody3D\n\nsignal died(int by);\n\nwhen di‸\n");
    assert_eq!(written(&items, "died"), "died(by) { }");
    // The rest is there already.
    let items = suggest("class Player : CharacterBody3D\n\nwhen $'My Door'.body‸(body) { }\n");
    assert_eq!(written(&items, "body_entered"), "body_entered");
}

#[test]
fn states_after_go() {
    let items = suggest("class Player : CharacterBody3D\n\nstate Idle { }\nstate Chase { }\n\nvoid ready() => go ‸;\n");
    assert_eq!(labels(items), ["Chase", "Idle"]);
}

#[test]
fn a_space_asks_only_after_some_words() {
    let after = |line: &str| {
        let player = format!("class Player : CharacterBody3D\n\nstate Idle {{ }}\n\nvoid ready() {{\n    {line}\n}}\n");
        labels(ask(&[("player.ember", &player), ("level.tscn", LEVEL)], |view, path, at| view.suggest_after_space(path, at).1))
    };
    assert_eq!(after("go ‸"), ["Idle"]);
    has(&after("Node n = this as ‸"), &["Node2D"]);
    has(&after("if (this is not ‸"), &["Node2D"]);
    has(&after("$'My ‸'"), &["My Door"]);
    assert!(after("position ‸").is_empty());
    assert!(after("bool b = not ‸").is_empty());
    assert!(after("return ‸").is_empty());
}

#[test]
fn names_inside_texts() {
    assert_eq!(in_code("if (Input.is_action_pressed(\"‸\")) { }")[..2], ["jump", "move_left"]);
    has(&in_code("float x = Input.get_axis(\"jump\", \"mo‸\");"), &["move_left"]);
    has(&in_code("if (is_in_group(\"‸"), &["heroes"]);
    let files = in_code("load(\"‸\");");
    assert_eq!(files[0], "res://bullets/fire.tscn");
    has(&in_code("load(\"fi‸\");"), &["res://bullets/fire.tscn"]);
    let items = suggest("class Player : CharacterBody3D\n\nvoid ready() {\n    load(\"res://bullets/fi‸\");\n}\n");
    assert_eq!(written(&items, "res://bullets/fire.tscn"), "fire.tscn");
    assert!(in_code("print(\"he‸\");").is_empty());
    assert!(in_code("// he‸").is_empty());
}

#[test]
fn whole_functions() {
    let items = suggest("class Player : CharacterBody3D\n\nphy‸\n");
    assert_eq!(written(&items, "void physics_process(float delta)"), "void physics_process(float delta) { }");
    let items = suggest("class Player : CharacterBody3D\n\nvoid pro‸\n");
    assert_eq!(written(&items, "process(float delta)"), "process(float delta) { }");
    let control = "class Player : Control\n\nminim‸\n";
    has(&labels(suggest(control)), &["Vector2 _get_minimum_size()"]);
    let state = "class Player : CharacterBody3D\n\nstate Idle {\n    en‸\n}\n";
    assert_eq!(written(&suggest(state), "void enter()"), "void enter() { }");
}

#[test]
fn overrides_in_full() {
    let base = (
        "enemy.ember",
        "abstract class Enemy : Node\n\n/// Takes life away.\nvoid hit(int amount, bool is_hard = false) { }\nabstract int worth();\nprivate void own() => own();\n",
    );
    let ask_for = |child: &str| ask(&[base, ("zombie.ember", child)], |view, path, at| view.suggest(path, at).1);
    let items = ask_for("class Zombie : Enemy\n\noverride ‸\n");
    let hit = "void hit(int amount, bool is_hard = false)";
    assert_eq!(written(&items, hit), format!("{hit} {{\n    base.hit(amount, is_hard);\n}}"));
    assert_eq!(items.iter().find(|i| i.label == hit).unwrap().doc, "Takes life away.");
    assert_eq!(written(&items, "int worth()"), "int worth() {\n    return 0;\n}");
    has_not(&labels(items), &["void own()", "void physics_process(float delta)"]);
    let items = ask_for("class Zombie : Enemy\n\nhi‸\n");
    assert!(written(&items, hit).starts_with("override void hit("));
}

/// What is written already isn't written twice.
#[test]
fn whole_functions_around_what_is_there() {
    let of = |line: &str| suggest(&format!("class Player : Control\n\n{line}\n"));
    assert_eq!(written(&of("void phy‸() { }"), "physics_process(float delta)"), "physics_process");
    assert_eq!(written(&of("phy‸(float delta) { }"), "void physics_process(float delta)"), "void physics_process");
    assert_eq!(written(&of("Vector2 min‸"), "_get_minimum_size()"), "_get_minimum_size() {\n    return Vector2();\n}");
    has_not(&labels(of("int phy‸")), &["physics_process(float delta)", "void physics_process(float delta)"]);
    let base = (
        "enemy.ember",
        "abstract class Enemy : Node\n\nint gold(int more) => more;\nvoid good() { }\nDictionary<string, int> goods() => {};\n",
    );
    let ask_for = |line: &str| {
        let child = format!("class Zombie : Enemy\n\n{line}\n");
        labels(ask(&[base, ("zombie.ember", &child)], |view, path, at| view.suggest(path, at).1))
    };
    assert_eq!(ask_for("override int go‸"), ["gold(int more)"]);
    assert_eq!(ask_for("override Dictionary<string,int> go‸"), ["goods()"]);
}

#[test]
fn paths_that_go_on() {
    let written_in =
        |code: &str, label: &str| written(&suggest(&format!("class Player : CharacterBody3D\n\nvoid ready() {{\n    {code}\n}}\n")), label);
    assert_eq!(in_code("$HUD/‸"), ["HUD/Start", "HUD/Timer"]);
    assert_eq!(written_in("$HUD/‸", "HUD/Timer"), "Timer");
    assert_eq!(written_in("$'‸'", "My Door"), "My Door");
    assert_eq!(written_in("$'‸", "My Door"), "My Door'");
    has(&in_code("int half = health / ‸"), &["health"]);
}

#[test]
fn classes_bring_their_using() {
    let items = suggest("/// The hero.\nclass Player : Node\n\nvoid ready() {\n    Ite‸\n}\n");
    let item = items.iter().find(|i| i.label == "Item").unwrap();
    assert_eq!(item.doc, "Something to carry.");
    assert_eq!((item.edits[0].span.start, item.edits[0].text.as_str()), (0, "using Game.Items;\n\n"));
    let items = suggest("using Game.Items;\n\nclass Player : Node\n\nIte‸\n");
    assert!(items.iter().find(|i| i.label == "Item").unwrap().edits.is_empty());
    has_not(&in_code("var x = new Inpu‸"), &["Input"]);
}

#[test]
fn values_of_an_enum() {
    let items =
        suggest("using Game.Items;\n\nclass Player : Node\n\nvoid use(Item item) {\n    switch (item.kind) {\n        ‸\n    }\n}\n");
    assert_eq!(written(&items, "Kind.Food"), "Kind.Food => ");
    assert_eq!(written(&items, "all of Kind"), "Kind.Food => { }\n        Kind.Key => { }\n        Kind.Potion => { }");
    let items = suggest(
        "class Player : Node\n\nenum Mode { Walk, Run }\nMode mode = Mode.Walk;\n\nint speed() {\n    return switch (mode) {\n        Mode.Walk => 1,\n        ‸\n    };\n}\n",
    );
    assert_eq!(written(&items, "Mode.Run"), "Mode.Run => ");
    has_not(&labels(items), &["Mode.Walk"]);
    let items = suggest(
        "class Player : Node\n\nenum Mode { Walk, Run }\nMode mode = Mode.Walk;\n\nint speed() {\n    return switch (mode) {\n        ‸\n    };\n}\n",
    );
    assert_eq!(written(&items, "all of Mode"), "Mode.Walk => 0,\n        Mode.Run => 0,");
    let wanted = labels(suggest("class Player : Node\n\nenum Mode { Walk, Run }\nMode mode = Mode.Walk;\n\nvoid ready() => mode = Ru‸;\n"));
    assert_eq!(wanted[0], "Mode.Run");
}

#[test]
fn variables_only_where_they_are() {
    let found = in_code("for (int step in 3) { int inner = step; } int other = 1; ‸");
    has(&found, &["other", "health", "if", "tween", "print"]);
    has_not(&found, &["step", "inner"]);
    has(&in_code("for (int step in 3) print(st‸);"), &["step"]);
    has(&in_code("Func<int, int> twice = amount => am‸;"), &["amount"]);
}

#[test]
fn fields_of_a_new_object() {
    let found = in_code("Item item = new Item(\"a\") { ‸ };");
    has(&found, &["price", "kind"]);
    has_not(&found, &["cost", "health"]);
}

#[test]
fn types_where_types_go() {
    let found = labels(suggest("class Player : Nod‸\n"));
    has(&found, &["Node", "Node3D"]);
    has(&labels(suggest("class Player : Node\n\nvoid take(Ite‸)\n")), &["Item"]);
    has(&labels(suggest("class Player : Node\n\n[Exp‸]\nint x = 1;\n")), &["Export"]);
    has(&labels(suggest("using Ga‸\n\nclass Player : Node\n")), &["Game.Items"]);
    has(&labels(suggest("using Game.‸\n\nclass Player : Node\n")), &["Items"]);
    has(&labels(suggest("class Player : Node\n\npri‸\n")), &["private"]);
}

#[test]
fn parameters_of_a_call() {
    let help = |line: &str| {
        let text = format!("using Game.Items;\n\nclass Player : Node3D\n\nsignal died(int by);\n\nvoid ready() {{\n    {line}\n}}\n");
        ask(&[("player.ember", &text), ("item.ember", ITEM)], |view, path, at| {
            let help = view.call_help(path, at)?;
            let shape = &help.shapes[help.shape];
            Some((shape.label.clone(), shape.parameters.get(help.parameter).cloned().unwrap_or_default()))
        })
    };
    let item = "Item(string name, int price = 1)".to_string();
    assert_eq!(help("var item = new Item(‸"), Some((item.clone(), "string name".into())));
    assert_eq!(help("var item = new Item(\"a\", ‸);"), Some((item.clone(), "int price = 1".into())));
    assert_eq!(help("var item = new Item(price: ‸"), Some((item, "int price = 1".into())));
    assert_eq!(help("died.emit(‸);"), Some(("emit(int by)".into(), "int by".into())));
    assert_eq!(help("position = Vector3(1, 2, ‸);").unwrap().1, "float z");
    assert_eq!(help("add_child(new Node3D(‸), true);").unwrap().0, "Node3D()");
    assert_eq!(help("var hit = cast_ray(position, ‸);").unwrap().1, "to");
    assert_eq!(help("print(1); ‸"), None);
}
