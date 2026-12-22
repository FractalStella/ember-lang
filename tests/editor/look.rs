//! Colours, tooltips and the outline.

use crate::ask;
use ember::editor::colours::Colour;
use ember::editor::outline::Entry;

/// The coloured words of a function's line.
fn colours(line: &str) -> Vec<(String, Colour)> {
    let text = format!(
        "class A : Node3D\n\nint field = 1;\nstatic int shared = 1;\nconst int MOST = 5;\nsignal died;\nenum Kind {{ Food }}\n\nstate Idle {{ }}\n\nvoid run(int given) {{\n{line}\n}}\n"
    );
    ask(&[("a.ember", &text)], |view, path, _| {
        let source = view.source(view.file(path).unwrap());
        let on_line = view.colours(0).into_iter().filter(|(span, _)| source.lines.line(span.start) == 12);
        on_line.map(|(span, colour)| (span.text(&source.text).to_string(), colour)).collect()
    })
}

#[track_caller]
fn expect(line: &str, wanted: &[(&str, Colour)]) {
    let wanted: Vec<(String, Colour)> = wanted.iter().map(|(t, c)| (t.to_string(), *c)).collect();
    assert_eq!(colours(line), wanted);
}

#[test]
fn words_have_their_colour() {
    use Colour::*;
    expect("field = given + shared + MOST;", &[("field", Field), ("given", Variable), ("shared", StaticField), ("MOST", Constant)]);
    expect("if (state == Idle) go Idle;", &[("if", Word), ("state", GameWord), ("Idle", State), ("go", GameWord), ("Idle", State)]);
    expect(
        "after 0.5s died.emit(); // hi",
        &[("after", GameWord), ("0.5s", Unit), ("died", Signal), ("emit", Function), ("// hi", Comment)],
    );
    expect("Kind k = Kind.Food;", &[("Kind", Enum), ("k", Variable), ("Kind", Enum), ("Food", EnumValue)]);
    expect("Vector3 v = $HUD.position;", &[("Vector3", ValueType), ("v", Variable), ("$HUD", Node), ("position", Field)]);
    expect("float a = 57deg * 2;", &[("float", Word), ("a", Variable), ("57deg", Unit), ("2", Number)]);
    expect("print($\"a {field} b\");", &[("print", Function), ("$\"a {", Text), ("field", Field), ("} b\"", Text)]);
    expect(
        "tween position.y to 1.0 in 1s;",
        &[("tween", GameWord), ("position", Field), ("y", Field), ("to", GameWord), ("1.0", Number), ("in", Word), ("1s", Unit)],
    );
}

#[track_caller]
fn tooltip(files: &[(&str, &str)], code: &str, text: &str) {
    let found = ask(files, |view, path, at| view.tooltip(path, at)).expect("there is a tooltip");
    assert_eq!((found.code.as_str(), found.text.as_str()), (code, text));
}

fn in_function(line: &str) -> String {
    format!(
        "class A : Node3D\n\n/// Who fired.\nlate A shooter;\nconst float MOST = 5.0;\n\n/// Hurts.\n/// A lot.\nvoid hit(int amount, bool hard = false) => shooter = this;\n\nvoid run(Node3D body, A[] all) {{\n    {line}\n}}\n"
    )
}

#[test]
fn tooltips() {
    let expect = |line: &str, code: &str, text: &str| tooltip(&[("a.ember", &in_function(line))], code, text);
    expect("print(all.whe‸re(e => true));", "where(e => test)", "Keeps the ones that pass. Replaces Godot's filter.");
    expect("print(57d‸eg);", "57deg", "0.9948 radians");
    expect("h‸it(1);", "void hit(int amount, bool hard = false)", "Hurts.\nA lot.");
    expect("shoo‸ter.hit(1);", "late A shooter", "Who fired.");
    expect("print(MO‸ST);", "const float MOST = 5.0", "");
    expect("print(bo‸dy);", "Node3D body", "");
    expect("if (body is A) bo‸dy.hit(1);", "Node3D body", "Checked above: here it is an A.");
    expect("aft‸er 1s hit(1);", "after 5s explode();", "Delays this line. The code below runs straight away.");
    expect("add_ch‸ild(body);", "void add_child(Node node, bool force_readable_name = false, Node.InternalMode internal = 0)", "");
    let late = in_function("").replace("late", "la‸te");
    tooltip(&[("a.ember", &late)], "late Player shooter;", "Filled by code later. Using it before then is an error.");
}

#[test]
fn every_word_has_help() {
    for word in ["state", "after", "where", "late", "[Export]", "find", "cast_ray", "deg", "is", "switch", "load", "using"] {
        let page = ember::editor::help::page(word).unwrap_or_default();
        assert!(page.lines().count() > 4, "{word}: {page}");
        assert!(!page.contains("**[") && !page.contains(".md)"), "{word}: {page}");
    }
}

#[test]
fn outline() {
    let text = "class A : Node\n\nconst int MOST = 1;\n\n#region Moving\nfloat speed = 1.0;\n\nstate Idle {\n    void enter() { }\n}\n#endregion\n\nwhen ready { }\nevery 2s print(1);\n\nenum Kind { X }\n\nclass B {\n    B() { }\n}\n";
    fn lines(entries: &[Entry], depth: usize, out: &mut Vec<String>) {
        for entry in entries {
            out.push(format!("{}{:?} {}", "  ".repeat(depth), entry.kind, entry.name));
            lines(&entry.inside, depth + 1, out);
        }
    }
    let mut found = Vec::new();
    ask(&[("a.ember", text)], |view, _, _| lines(&view.outline(0), 0, &mut found));
    let wanted = [
        "Class A",
        "  Constant MOST",
        "  Region Moving",
        "    Field speed",
        "    State Idle",
        "      Function enter",
        "  When when ready",
        "  When every 2s print(1)",
        "  Enum Kind",
        "Class B",
        "  Constructor B",
    ];
    assert_eq!(found, wanted);
}
