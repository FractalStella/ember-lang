//! What shows on hover, with its colours. A coloured piece is written as `<Colour:piece>`.

use crate::ask;
use ember::editor::coloured::BlockKind;

const PLAYER: (&str, &str) = (
    "player.ember",
    "class Player : Node2D\n\nenum Mood { Calm, Angry }\n\nint health = 100;\n\nvoid heal(int amount) => health += amount;\n",
);
const SCENE: (&str, &str) = (
    "lamp.tscn",
    "[gd_scene format=3]\n\n[ext_resource type=\"Script\" path=\"res://lamp.ember\" id=\"1\"]\n\n[node name=\"Lamp\" type=\"Node2D\"]\nscript = ExtResource(\"1\")\n\n[node name=\"Flame\" type=\"Sprite2D\" parent=\".\"]\n",
);

fn shown(line: &str) -> Vec<(BlockKind, String)> {
    let text = format!(
        "class Lamp : Node2D\n\nlate Player shooter;\nsignal died(int score);\n\n/// Hits a Player.\nvoid hit(Player who, int power = 1) => who.heal(power);\n\nstate Idle {{ }}\n\nvoid run(int size, Player p) {{\n    {line}\n}}\n"
    );
    ask(&[("lamp.ember", &text), PLAYER, SCENE], |view, path, at| {
        let (_, blocks) = view.pointed_at(view.file(path).unwrap(), at).unwrap_or_default();
        let written = |b: &ember::editor::coloured::Block| {
            b.parts.iter().map(|(t, c)| c.map_or(t.clone(), |c| format!("<{c:?}:{t}>"))).collect::<String>()
        };
        blocks.iter().map(|b| (b.kind, written(b))).collect()
    })
}

#[track_caller]
fn expect(line: &str, wanted: &[(BlockKind, &str)]) {
    let found = shown(line);
    let found: Vec<(BlockKind, &str)> = found.iter().map(|(k, t)| (*k, t.as_str())).collect();
    assert_eq!(found, wanted, "{line}");
}

#[test]
fn tooltips_look_like_code() {
    use BlockKind::*;
    expect(
        "h‸it(shooter);",
        &[
            (Code, "<Word:void> <Function:hit>(<Class:Player> <Variable:who>, <Word:int> <Variable:power> = <Number:1>)"),
            (Text, "Hits a <Class:Player>."),
        ],
    );
    expect("print(shoo‸ter);", &[(Code, "<Word:late> <Class:Player> <Field:shooter>")]);
    expect("died.emit(si‸ze);", &[(Code, "<Word:int> <Variable:size>")]);
    expect("di‸ed.emit(1);", &[(Code, "<Word:signal> <Signal:died>(<Word:int> <Variable:score>)")]);
    expect(
        "go Id‸le;",
        &[(Code, "<GameWord:state> <State:Idle>"), (Text, "A mode with its own functions and variables. go switches to it.")],
    );
    expect("print(Player.Mo‸od.Calm);", &[(Code, "<Word:enum> <Enum:Mood> { <EnumValue:Calm>, <EnumValue:Angry> }")]);
    expect("$Fla‸me.hide();", &[(Code, "<Class:Sprite2D><Node: Flame>"), (Text, "A node in <Text:lamp.tscn>.")]);
    expect(
        "aft‸er 1s hit(shooter);",
        &[(Code, "<GameWord:after> <Unit:5s> <Function:explode>();"), (Text, "Delays this line. The code below runs straight away.")],
    );
}

#[test]
fn messages_colour_their_names() {
    use BlockKind::*;
    expect("shooter.he‸el(1);", &[(Error, "<Class:Player> has no function \"<Function:heel>\", did you mean heal?")]);
    expect("$Fl‸am.hide();", &[(Error, "<Text:lamp.tscn> has no node \"<Node:Flam>\"")]);
    expect("go Id‸el;", &[(Error, "<Class:Lamp> has no state \"<State:Idel>\"")]);
    expect("int x = \"h‸i\";", &[(Error, "<Variable:x> is an <Word:int>, this is a <Word:string>")]);
    expect("$Flame.vis‸ibilty.connect(run);", &[(Error, "<Class:Sprite2D> has no field \"<Field:visibilty>\", did you mean visible?")]);
    // `is` is a plain word here, `a` too.
    expect("check ‸p is Player;", &[(Code, "<Class:Player> <Variable:p>"), (Warning, "<Variable:p> already is a <Class:Player>")]);
    expect(
        "print(shooter i‸s Player);",
        &[(Code, "<Variable:body> <Word:is> <Class:Player>"), (Text, "Asks what something is. Inside the if it works as one.")],
    );
    expect(
        "swi‸tch (Player.Mood.Calm) { Player.Mood.Calm => print(1); }",
        &[
            (Code, "<Word:switch> (<Variable:kind>) { }"),
            (Text, "Picks one of several cases. An enum needs all its values, or default."),
            (Error, "<Word:switch> doesn't cover <Enum:Mood>.<EnumValue:Angry>"),
        ],
    );
}
