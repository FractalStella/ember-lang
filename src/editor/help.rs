//! What the words of Ember do: one line for tooltips, and the page of the language guide that explains more.

use crate::check::linq;

struct Word {
    name: &'static str,
    /// How it's written
    usage: &'static str,
    text: &'static str,
}

const fn word(name: &'static str, usage: &'static str, text: &'static str) -> Word {
    Word { name, usage, text }
}

const WORDS: &[Word] = &[
    // Game words
    word("state", "state Chase { }", "A mode with its own functions and variables. go switches to it."),
    word("go", "go Chase;", "Switches to another state, and leaves this function."),
    word("after", "after 5s explode();", "Delays this line. The code below runs straight away."),
    word("await", "await 0.5s;", "Pauses this function, then carries on."),
    word("every", "every 2s heal();", "Repeats this."),
    word("when", "when $Button.pressed => start();", "Runs this each time the signal is sent."),
    word("tween", "tween door.position.y to 3.0 in 0.5s;", "Changes a value smoothly."),
    word("cooldown", "cooldown 0.3s;", "Leaves the function if it was called too soon."),
    word("stays", "float fuel = 100.0 stays 0.0 to 100.0;", "Keeps the value between two limits, always."),
    word("check", "check amount > 0;", "Must be true. If not, Forge pauses here. Removed from the exported game."),
    word("with", "tween x to 1.0 in 1s with bounce;", "How the value moves: bounce, elastic, back, sine..."),
    // Functions Ember adds
    word("find", "find(Car)", "Finds something in the scene by its type."),
    word("find_all", "find_all(Enemy)", "Finds everything of this type in the scene."),
    word("cast_ray", "cast_ray(from, to, ignore: this)", "Gives the first thing between two points, or null."),
    word("next_frame", "await next_frame();", "Waits until the next frame."),
    word("next_physics_frame", "await next_physics_frame();", "Waits until the next physics frame."),
    word("range", "range(5, 10)", "The whole numbers from the first up to, but not including, the last."),
    word("load", "load(\"res://bullet.tscn\")", "Reads a file of the game when this line runs."),
    word("preload", "preload(\"res://bullet.tscn\")", "Reads a file of the game together with this script."),
    // Lists
    word("where", "where(e => test)", "Keeps the ones that pass."),
    word("select", "select(e => value)", "Gives one value for each."),
    word("order_by", "order_by(e => key)", "Sorted, smallest first. The old list stays as it is."),
    word("order_by_descending", "order_by_descending(e => key)", "Sorted, largest first. The old list stays as it is."),
    word("first", "first(e => test)", "The first one that passes. Stops the game if there is none."),
    word("first_or_null", "first_or_null(e => test)", "The first one that passes, or null."),
    word("any", "any(e => test)", "Is there one that passes?"),
    word("all", "all(e => test)", "Do all of them pass?"),
    word("count", "count(e => test)", "How many pass."),
    word("sum", "sum(e => number)", "The total."),
    word("min_by", "min_by(e => key)", "The one with the lowest, or null when the list is empty."),
    word("max_by", "max_by(e => key)", "The one with the highest, or null when the list is empty."),
    word("take", "take(3)", "Only the first few."),
    word("skip", "skip(3)", "All but the first few."),
    word("distinct", "distinct()", "Without repeats."),
    word("group_by", "group_by(e => key)", "A dictionary with a list for each key."),
    word("to_dictionary", "to_dictionary(e => key)", "A dictionary with one item for each key."),
    word("of_type", "of_type(Enemy)", "Only that kind, already typed."),
    // What stands before a field, function or class
    word("late", "late Player shooter;", "Filled by code later. Using it before then is an error."),
    word("readonly", "readonly Wheel[] wheels = [];", "Filled once: where it's written or in the constructor."),
    word("const", "const float MAX = 100.0;", "Fixed before the game runs."),
    word("static", "static int cars_made = 0;", "One for the whole game, not one for each object."),
    word("private", "private float heat;", "Only this class can use it."),
    word("protected", "protected int gear;", "Only this class and those built on it can use it."),
    word("override", "override void hit() { }", "Takes the place of the parent's version. base.hit() still runs that one."),
    word("abstract", "abstract void attack();", "Has no body here: every class built on this one writes its own."),
    word("interface", "interface IDamageable { }", "A list of functions that a class promises to have."),
    word("signal", "signal died(Enemy by);", "Tells whoever listens that something happened."),
    word("namespace", "namespace Game.Map", "Groups classes, so big games stay tidy."),
    word("using", "using Game.Map;", "Lets this file use the classes of a namespace."),
    word("get", "get => fuel > 0.0;", "Works the value out each time somebody reads it."),
    word("set", "set { health = value; }", "Runs each time somebody changes the value. value is the new one."),
    // Values
    word("this", "this", "The object this code belongs to."),
    word("base", "base.ready();", "The parent class's version of a function."),
    word("is", "body is Player", "Asks what something is. Inside the if it works as one."),
    word("as", "body as Player", "Treats it as another type, or null when it isn't one."),
    word("in", "item in bag", "Is it in there?"),
    word("var", "var player = new Player();", "The type is clear from the right side, so it isn't written."),
    word("switch", "switch (kind) { }", "Picks one of several cases. An enum needs all its values, or default."),
    word("enter", "void enter() { }", "Runs when its state starts."),
    word("exit", "void exit() { }", "Runs when its state ends."),
    word("deg", "90deg", "Degrees. Godot counts in radians, so it becomes those."),
    // Tags
    word("[Export]", "[Export] float speed = 5.0;", "Shows the field in the inspector."),
    word("[Group]", "[Group(\"Icons\")]", "A heading in the inspector for the fields below it."),
    word("[OnReady]", "[OnReady] Vector3 start = global_position;", "Works the value out just before ready()."),
    word("[Tool]", "[Tool]", "The class also runs inside the editor."),
    word("[Icon]", "[Icon(\"res://icons/coin.svg\")]", "The icon for the class."),
    word("[Rpc]", "[Rpc(\"any_peer\", \"call_local\")]", "The function can be called over the network."),
];

/// How a word is written, and what it does.
pub fn tooltip(name: &str) -> Option<(&'static str, String)> {
    let word = WORDS.iter().find(|w| w.name == name)?;
    let godots = linq::godot_function(name).map(|f| format!(" Replaces Godot's {f}.")).unwrap_or_default();
    Some((word.usage, format!("{}{godots}", word.text)))
}

const PAGES: &[&str] = &[
    include_str!("../../spec/5-game-words.md"),
    include_str!("../../spec/2-code.md"),
    include_str!("../../spec/4-null-and-types.md"),
    include_str!("../../spec/3-classes.md"),
    include_str!("../../spec/1-basics.md"),
    include_str!("../../spec/6-scenes-and-files.md"),
];

/// The part of the language guide about a word, as Markdown.
pub fn page(name: &str) -> Option<String> {
    let (usage, text) = tooltip(name)?;
    let title = match name {
        "deg" => "Types".to_string(),
        "load" | "preload" => "Files".into(),
        "namespace" | "using" => "A file".into(),
        "switch" => "Switch".into(),
        "interface" => "Interfaces".into(),
        "signal" => "Signals".into(),
        "override" | "abstract" | "base" => "Building on another class".into(),
        "private" | "protected" | "static" | "const" | "readonly" => "Fields".into(),
        "is" | "as" => "Checks are remembered".into(),
        _ if name.starts_with('[') => "Tags".into(),
        _ if linq::NAMES.contains(&name) => "LINQ".into(),
        _ => format!("`{name}`"),
    };
    let section = PAGES.iter().find_map(|page| {
        let start = page.lines().find(|l| l.starts_with("## ") && l.contains(&title))?;
        let from = page.find(start)?;
        let body = &page[from + start.len()..];
        Some(&page[from..from + start.len() + body.find("\n## ").unwrap_or(body.len())])
    });
    let section = section.map(|s| s.to_string()).unwrap_or_default();
    // Notes for whoever changes the language, and links that only work between those files.
    let plain: Vec<String> = section.lines().map(|l| without_notes(l).trim_end().to_string()).collect();
    Some(format!("# {usage}\n\n{text}\n\n{}", plain.join("\n")).trim_end().to_string())
}

/// Takes `**[P5]**` out, and keeps only the words of `[page 4](4-null-and-types.md)`.
fn without_notes(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find("**[") {
        let end = rest[at..].find("]**").map_or(rest.len(), |e| at + e + 3);
        out.push_str(rest[..at].trim_end());
        rest = &rest[end..];
    }
    out.push_str(rest);
    while let Some(at) = out.find("](").filter(|at| out[*at..].contains(".md")) {
        let Some(end) = out[at..].find(')') else { break };
        out.replace_range(at..at + end + 1, "");
        if let Some(open) = out[..at].rfind('[') {
            out.remove(open);
        }
    }
    out
}
