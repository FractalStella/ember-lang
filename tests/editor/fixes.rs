use crate::ask;
use ember::editor::find::apply;
use ember::source::Span;

/// Each fix at the cursor: its title, and the file with it. Only the file with the cursor.
fn fixes(files: &[(&str, &str)]) -> Vec<(String, String)> {
    ask(files, |view, path, at| {
        let found = view.fixes(path, Span { start: at, end: at });
        let text = view.text(path).unwrap();
        found.into_iter().map(|(_, fix)| (fix.title, fix.edits.get(path).map_or(String::new(), |e| apply(text, e)))).collect()
    })
}

/// Checks that one fix turns `before` into `after`.
#[track_caller]
fn expect_in(others: &[(&str, &str)], before: &str, title: &str, after: &str) {
    let mut files = others.to_vec();
    files.push(("player.ember", before));
    let found = fixes(&files);
    let Some((_, text)) = found.iter().find(|(t, _)| t == title) else {
        panic!("no \"{title}\" in {:?}", found.iter().map(|f| &f.0).collect::<Vec<_>>())
    };
    assert_eq!(text, after);
}

/// The same, inside a function.
#[track_caller]
fn expect_code(before: &str, title: &str, after: &str) {
    let file = |code: &str| {
        format!("class Player : Node3D\n\nPlayer? friend;\nint health = 1;\n\nvoid run(Variant data, Node3D body) {{\n    {code}\n}}\n")
    };
    expect_in(&[], &file(before), title, &file(after));
}

#[track_caller]
fn expect_class(before: &str, title: &str, after: &str) {
    let file = |code: &str| format!("class Player : Node3D\n\n{code}\n");
    expect_in(&[], &file(before), title, &file(after));
}

#[test]
fn using_and_spelling() {
    let map = ("map.ember", "namespace Game.Map\n\nclass Map : Node\n\nvoid refresh_hint() { }\n");
    expect_in(
        &[map],
        "class Player : Node\n\nMa‸p? map;\n",
        "Add using Game.Map;",
        "using Game.Map;\n\nclass Player : Node\n\nMap? map;\n",
    );
    let file = |name: &str| format!("using Game.Map;\n\nclass Player : Node\n\nvoid run(Map map) => map.{name}();\n");
    expect_in(&[map], &file("refesh‸_hint"), "Change to refresh_hint", &file("refresh_hint"));
    expect_code("print(heal‸h);", "Change to health", "print(health);");
    expect_class("void phisics‸_process() { }", "Change to physics_process", "void physics_process() { }");
}

#[test]
fn null() {
    expect_code("frie‸nd.run(1, this);", "Only when friend isn't null", "if (friend != null) friend.run(1, this);");
    expect_code("frie‸nd.run(1, this);", "Use ?.", "friend?.run(1, this);");
    expect_code("Player p = fi‸nd(Player);", "Add else return", "Player p = find(Player) else return;");
    expect_code("Player p = fi‸nd(Player);", "Make it Player?", "Player? p = find(Player);");
    expect_class("Player oth‸er;", "Add late: code fills it later", "late Player other;");
    expect_class("private Player oth‸er;", "Add late: code fills it later", "private late Player other;");
    expect_class("Player oth‸er;", "Make it Player?: it can be null", "Player? other;");
    expect_code("int amount = da‸ta;", "Add as int ?? 0", "int amount = data as int ?? 0;");
    expect_code("string name = da‸ta;", "Add as string ?? \"\"", "string name = data as string ?? \"\";");
}

#[test]
fn switches() {
    let class = "enum Kind { A, B, C }\nKind kind = Kind.A;\n\n";
    expect_class(
        &format!("{class}void run() {{\n    swit‸ch (kind) {{\n        Kind.A => print(1);\n    }}\n}}"),
        "Add Kind.B, Kind.C",
        &format!(
            "{class}void run() {{\n    switch (kind) {{\n        Kind.A => print(1);\n        Kind.B => {{ }}\n        Kind.C => {{ }}\n    }}\n}}"
        ),
    );
    expect_class(
        &format!("{class}int run() {{\n    return swit‸ch (kind) {{\n        Kind.A => 1,\n        Kind.B => 2\n    }};\n}}"),
        "Add Kind.C",
        &format!(
            "{class}int run() {{\n    return switch (kind) {{\n        Kind.A => 1,\n        Kind.B => 2,\n        Kind.C => 0,\n    }};\n}}"
        ),
    );
}

#[test]
fn missing_functions() {
    let usable = ("usable.ember", "interface IUsable\n\nvoid use(int force);\nbool can_use();\n");
    expect_in(
        &[usable],
        "class Pla‸yer : Node, IUsable\n\nint x = 1;\n",
        "Add the 2 missing functions",
        "class Player : Node, IUsable\n\nint x = 1;\n\nbool can_use() {\n    return false;\n}\n\nvoid use(int force) {\n    \n}\n",
    );
    let weapon = ("weapon.ember", "abstract class Weapon : Node\n\nabstract void fire();\n");
    expect_in(
        &[weapon],
        "class Pla‸yer : Weapon\n",
        "Add the missing function",
        "class Player : Weapon\n\noverride void fire() {\n    \n}\n",
    );
    expect_class(
        "void run(int amount) => hea‸l(amount, 2.0);",
        "Create heal()",
        "void run(int amount) => heal(amount, 2.0);\n\nvoid heal(int amount, float value) {\n    \n}",
    );
    let door = ("door.ember", "class Door : Node\n");
    let found = fixes(&[door, ("player.ember", "class Player : Node\n\nvoid run(Door door) => door.op‸en();\n")]);
    assert!(found.iter().any(|f| f.0 == "Create open() in Door"), "{found:?}");
}

#[test]
fn overriding() {
    let base = ("base.ember", "class Base : Node\n\nint made = 0;\nvoid ready() => made = 1;\nvoid hit() { }\n");
    expect_in(&[base], "class Player : Base\n\nvoid hi‸t() { }\n", "Add override", "class Player : Base\n\noverride void hit() { }\n");
    expect_in(
        &[base],
        "class Player : Base\n\noverride void rea‸dy() {\n    print(1);\n}\n",
        "Add base.ready()",
        "class Player : Base\n\noverride void ready() {\n    base.ready();\n    print(1);\n}\n",
    );
    expect_in(
        &[base],
        "class Player : Base\n\noverride void rea‸dy() => print(1);\n",
        "Add base.ready()",
        "class Player : Base\n\noverride void ready() {\n    base.ready();\n    print(1);\n}\n",
    );
}

#[test]
fn small_things() {
    expect_code("if (health > 0)\n        pri‸nt(1);", "Add { }", "if (health > 0) {\n        print(1);\n    }");
    expect_code("var amou‸nt = health * 2 + 1;", "Write the type: int", "int amount = health * 2 + 1;");
    expect_class("Vector3 start = global_posi‸tion;", "Add [OnReady]", "[OnReady] Vector3 start = global_position;");
    expect_class("[Export] int a = 1;\nint b = a‸;", "Add [OnReady]", "[Export] int a = 1;\n[OnReady] int b = a;");
    expect_code("print(1)‸", "Add ;", "print(1);");
    expect_in(
        &[("m.ember", "namespace M\n\nclass Q : Node\n")],
        "using M‸;\nclass Player : Node\n",
        "Remove this line",
        "class Player : Node\n",
    );
}

#[test]
fn habits() {
    expect_code("sel‸f.health = 2;", "Change to this", "this.health = 2;");
    expect_class("void _rea‸dy() { }", "Change to ready", "void ready() { }");
    expect_code("for‸each (int i in 3) print(i);", "Change to for", "for (int i in 3) print(i);");
    expect_code("Vector3 v = n‸ew Vector3(1, 2, 3);", "Remove new", "Vector3 v = Vector3(1, 2, 3);");
    expect_code("float f = 1.‸5f;", "Change to 1.5", "float f = 1.5;");
    expect_code("asse‸rt(health > 0);", "Change to check", "check (health > 0);");
    expect_class("Str‸ing title = \"\";", "Change to string", "string title = \"\";");
    expect_class("public‸ int x = 1;", "Remove public", "int x = 1;");
    expect_code("string s = 'he‸y';", "Use \" \"", "string s = \"hey\";");
    expect_code("after 5‸ print(1);", "Change to 5s", "after 5s print(1);");
}

/// What stands around the code changes what a fix may write.
#[test]
fn fixes_fit_their_place() {
    let title = "Only when friend isn't null";
    let safe = "if (friend != null) friend.run(1, this);";
    expect_code("if (health > 0) frie‸nd.run(1, this); else print(1);", title, &format!("if (health > 0) {{ {safe} }} else print(1);"));
    expect_code("if (health > 0) print(1); else frie‸nd.run(1, this);", title, &format!("if (health > 0) print(1); else {{ {safe} }}"));
    expect_code("after 1s frie‸nd.run(1, this);", title, &format!("after 1s {{ {safe} }}"));
    expect_code("print(1); // {\n    frie‸nd.run(1, this);", title, &format!("print(1); // {{\n    {safe}"));
    let found = fixes(&[("player.ember", "class Player : Node\n\nPlayer? friend;\n\nvoid run() => frie‸nd.run();\n")]);
    assert_eq!(found.iter().map(|f| &*f.0).collect::<Vec<_>>(), ["Use ?."]);

    expect_code("if (health > 0) // why\n        pri‸nt(1);", "Add { }", "if (health > 0) { // why\n        print(1);\n    }");
    expect_code("int a = da‸ta;", "Add as int ?? 0", "int a = data as int ?? 0;");
    let choice = "class Player : Node\n\nvoid run(Variant a, Variant b, bool ok) {\n    int x = ok ?‸ a : b;\n}\n";
    for (title, text) in fixes(&[("player.ember", choice)]) {
        let whole = title != "Add as int ?? 0"
            || text.contains("(ok ? a : b) as int ?? 0")
            || text.contains("a as int ?? 0 :")
            || text.contains(": b as int ?? 0;");
        assert!(whole, "{text}");
    }
    let class = "enum Kind { A, B }\nKind kind = Kind.A;\n\n";
    expect_class(
        &format!("{class}int run() => swit‸ch (kind) {{\n    Kind.A => 1 // one\n}};"),
        "Add Kind.B",
        &format!("{class}int run() => switch (kind) {{\n    Kind.A => 1, // one\n    Kind.B => 0,\n}};"),
    );
    let map = ("map.ember", "namespace Game.Map\n\nclass Map : Node\n");
    expect_in(
        &[map],
        "\u{feff}class Player : Node\n\nMa‸p? map;\n",
        "Add using Game.Map;",
        "\u{feff}using Game.Map;\n\nclass Player : Node\n\nMap? map;\n",
    );
    expect_class("static void run() => hea‸l();", "Create heal()", "static void run() => heal();\n\nstatic void heal() {\n    \n}");
    expect_class(
        "static void run() => Player.hea‸l();",
        "Create heal()",
        "static void run() => Player.heal();\n\nstatic void heal() {\n    \n}",
    );
}

#[test]
fn new_functions_give_a_value_of_their_type() {
    let shape = ("shape.ember", "enum Kind { A, B }\n\ninterface IShape\n\nVector3 middle();\nKind kind();\nColor? colour();\n");
    let before = "class Pla‸yer : Node, IShape\n";
    let found = fixes(&[shape, ("player.ember", before)]);
    let text = &found.iter().find(|f| f.0 == "Add the 3 missing functions").unwrap_or_else(|| panic!("{found:?}")).1;
    assert!(text.contains("return Vector3();") && text.contains("return Kind.A;") && text.contains("return null;"), "{text}");
    let after = fixes(&[shape, ("player.ember", &format!("‸{text}"))]);
    assert!(after.is_empty(), "{after:?}");
}

#[test]
fn private_and_tidy() {
    let text = "class Player : Node\n\nint he‸alth = 1;\n\nvoid ready() => health++;\n";
    ask(&[("player.ember", text)], |view, path, _| {
        let hints = view.could_be_private(&[0]);
        assert_eq!(hints.iter().map(|h| h.2.as_str()).collect::<Vec<_>>(), ["only this class uses health: it could be private"]);
        let fix = view.private_fix(0, hints[0].1).unwrap();
        assert!(apply(view.text(path).unwrap(), &fix.edits[path]).contains("\nprivate int health = 1;"));
    });
    let other = ("other.ember", "class Other : Node\n\nvoid run(Player player) => print(player.health);\n");
    ask(&[("player.ember", text), other], |view, _, _| assert!(view.could_be_private(&[0]).is_empty()));
}
