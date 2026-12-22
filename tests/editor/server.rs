//! A whole talk with `ember editor`, as a code editor has it.

use ember::editor::json::Json;
use ember::editor::position::Positions;
use ember::editor::server;
use ember::source::Span;
use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Read, Write};
use std::path::PathBuf;

const ENEMY: &str = "class Enemy : Node2D\n\nint health = 100;\n\nvoid hit(int power) {\n    health -= power;\n}\n";
const DOOR: &str = "class Door : Node2D\n\nEnemy? guard;\n\nvoid ready() {\n    guard?.hit(5); // «é» 😀\n}\n";
const OLD: &str = "extends Node\n\nvar enemy: Enemy\n\nfunc _ready():\n\tenemy.hit(3)\n";

/// A game on disk and an editor that has it open.
struct Editor {
    folder: PathBuf,
    input: PipeWriter,
    output: BufReader<PipeReader>,
    last_id: u32,
    /// The problems that were sent, by the end of the name of the file.
    problems: Vec<(String, Json)>,
}

impl Editor {
    fn start(name: &str, files: &[(&str, &str)]) -> Editor {
        let folder = std::env::temp_dir().join(format!("ember editor {name} {}", std::process::id()));
        _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("project.godot"), "").unwrap();
        for (path, text) in files {
            std::fs::write(folder.join(path), text).unwrap();
        }
        let (questions, input) = std::io::pipe().unwrap();
        let (output, answers) = std::io::pipe().unwrap();
        std::thread::Builder::new().stack_size(64 << 20).spawn(|| server::run(questions, answers)).unwrap();
        let mut editor = Editor { folder, input, output: BufReader::new(output), last_id: 0, problems: Vec::new() };
        let uri = editor.uri("");
        let answer = editor.ask("initialize", object([("rootUri", uri.into()), ("capabilities", Json::Null)]));
        assert!(answer.get("capabilities").get("renameProvider").get("prepareProvider").is_true());
        editor.tell("initialized", Json::Null);
        editor
    }

    fn uri(&self, path: &str) -> String {
        let path = self.folder.join(path).to_string_lossy().replace('\\', "/").replace(' ', "%20");
        format!("file://{}{}", if path.starts_with('/') { "" } else { "/" }, path.trim_end_matches('/'))
    }

    fn send(&mut self, message: Json) {
        let body = message.with("jsonrpc", "2.0").to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    }

    fn tell(&mut self, method: &str, params: Json) {
        self.send(object([("method", method.into()), ("params", params)]));
    }

    fn hear(&mut self) -> Json {
        let mut head = String::new();
        self.output.read_line(&mut head).unwrap();
        let length = head.trim().strip_prefix("Content-Length: ").unwrap().parse().unwrap();
        self.output.read_line(&mut String::new()).unwrap();
        let mut body = vec![0; length];
        self.output.read_exact(&mut body).unwrap();
        let message = Json::read(std::str::from_utf8(&body).unwrap()).unwrap();
        if message.get("method").text() == Some("textDocument/publishDiagnostics") {
            let params = message.get("params");
            let name = params.get("uri").text().unwrap().rsplit('/').next().unwrap().to_string();
            self.problems.retain(|(n, _)| *n != name);
            self.problems.push((name, params.get("diagnostics").clone()));
        }
        message
    }

    fn whole_answer(&mut self, method: &str, params: Json) -> Json {
        self.last_id += 1;
        self.send(object([("id", self.last_id.into()), ("method", method.into()), ("params", params)]));
        loop {
            let message = self.hear();
            if message.get("id").number() == Some(self.last_id) {
                return message;
            }
        }
    }

    fn ask(&mut self, method: &str, params: Json) -> Json {
        self.whole_answer(method, params).get("result").clone()
    }

    fn document(&self, path: &str) -> Json {
        object([("uri", self.uri(path).into())])
    }

    fn open(&mut self, path: &str, text: &str) {
        let document = self.document(path).with("text", text);
        self.tell("textDocument/didOpen", object([("textDocument", document)]));
    }

    /// Types something in place of a part of the file.
    fn types(&mut self, path: &str, text: &str, from: &str, to: &str) {
        let start = text.find(from).unwrap() as u32;
        let range = Positions::of(text).range(Span { start, end: start + from.len() as u32 });
        let change = object([("range", range), ("text", to.into())]);
        self.tell("textDocument/didChange", object([("textDocument", self.document(path)), ("contentChanges", vec![change].into())]));
    }

    /// The question about the place where some text is.
    fn at(&self, path: &str, text: &str, place: &str) -> Json {
        let position = Positions::of(text).position(text.find(place).unwrap() as u32);
        object([("textDocument", self.document(path)), ("position", position)])
    }

    fn messages(&self, name: &str) -> Vec<String> {
        let list = self.problems.iter().find(|(n, _)| n == name).map(|(_, list)| list.list()).unwrap_or_default();
        list.iter().map(|p| p.get("message").text().unwrap().to_string()).collect()
    }

    /// Waits until the problems of a file are like this.
    fn waits_for(&mut self, name: &str, wanted: impl Fn(&[String]) -> bool) {
        while !wanted(&self.messages(name)) {
            self.hear();
        }
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn object<const N: usize>(parts: [(&str, Json); N]) -> Json {
    Json::object(parts)
}

#[test]
fn finds_mistakes_while_typing_also_in_other_files() {
    let mut editor = Editor::start("typing", &[("enemy.ember", ENEMY), ("door.ember", DOOR)]);
    editor.open("enemy.ember", ENEMY);
    editor.types("enemy.ember", ENEMY, "hit", "strike");
    editor.waits_for("door.ember", |m| m.iter().any(|m| m.contains("hit")));
    editor.types("enemy.ember", &ENEMY.replace("hit", "strike"), "strike", "hit");
    editor.waits_for("door.ember", |m| m.is_empty());
}

#[test]
fn columns_count_as_editors_do() {
    let text = DOOR.replace("guard?.hit(5); // «é» 😀", "print(\"«é» 😀\", guard); guard?.hot(5);");
    let mut editor = Editor::start("columns", &[("enemy.ember", ENEMY)]);
    editor.open("door.ember", &text);
    editor.waits_for("door.ember", |m| !m.is_empty());
    let (_, list) = editor.problems.iter().find(|p| p.0 == "door.ember").unwrap();
    let wrong = list.list().iter().find(|p| p.get("severity").number() == Some(1)).unwrap();
    let line = text.lines().nth(5).unwrap();
    let column = line[..line.find("hot").unwrap()].encode_utf16().count() as u32;
    assert_eq!(wrong.get("range").get("start").get("character").number(), Some(column));
    // Emoji count as two: the place after them is still found.
    let tooltip = editor.ask("textDocument/hover", editor.at("door.ember", &text, "guard?.hot"));
    assert!(tooltip.get("contents").get("value").text().unwrap().starts_with("Enemy? guard"), "{tooltip}");
}

#[test]
fn renames_in_every_language() {
    let mut editor = Editor::start("rename", &[("enemy.ember", ENEMY), ("door.ember", DOOR), ("old.gd", OLD)]);
    editor.open("enemy.ember", ENEMY);
    let place = editor.at("enemy.ember", ENEMY, "hit");
    let answer = editor.ask("textDocument/rename", place.with("newName", "strike"));
    let Json::Object(changes) = answer.get("changes") else { panic!("{answer}") };
    let mut names: Vec<&str> = changes.iter().map(|(uri, _)| uri.rsplit('/').next().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["door.ember", "enemy.ember", "old.gd"]);
    let taken = editor.whole_answer("textDocument/rename", editor.at("enemy.ember", ENEMY, "hit").with("newName", "health"));
    assert!(taken.get("error").get("message").text().is_some(), "{taken}");
}

#[test]
fn jumps_to_code_and_to_help() {
    let mut editor = Editor::start("jump", &[("enemy.ember", ENEMY), ("door.ember", DOOR)]);
    editor.open("door.ember", DOOR);
    let spots = editor.ask("textDocument/definition", editor.at("door.ember", DOOR, "hit"));
    assert!(spots.list()[0].get("uri").text().unwrap().ends_with("enemy.ember"));
    assert_eq!(spots.list()[0].get("range").get("start").get("line").number(), Some(4));
    let spots = editor.ask("textDocument/definition", editor.at("door.ember", DOOR, "ready"));
    assert_eq!(spots.list()[0].get("uri").text(), Some("godot:Node._ready"));
    let page = editor.ask("ember/help", object([("word", "tween".into())]));
    assert!(page.text().unwrap().contains("tween"));
}

#[test]
fn helps_while_paused() {
    let mut editor = Editor::start("paused", &[("enemy.ember", ENEMY), ("door.ember", DOOR)]);
    editor.open("enemy.ember", ENEMY);
    let document = || ("textDocument", object([("uri", editor.uri("enemy.ember").into())]));
    let (lines, breakpoint) = (object([document()]), object([document(), ("line", 4.into())]));
    assert_eq!(editor.ask("ember/lines", lines).get("lines").to_string(), "[2,5]");
    assert_eq!(editor.ask("ember/breakpoint", breakpoint).number(), Some(5));
    let call = object([("path", "res://enemy.ember".into()), ("line", 6.into()), ("function", "hit".into())]);
    assert_eq!(editor.ask("ember/calls", object([("calls", vec![call.clone()].into())])).to_string(), "[\"hit\"]");
    let given = vec![object([("name", "power".into()), ("value", "5".into())])];
    let groups = editor.ask("ember/variables", object([("call", call), ("variables", given.into())]));
    assert_eq!(groups.list()[0].get("variables").list()[0].get("type").text(), Some("int"), "{groups}");
}

#[test]
fn suggests_and_fixes() {
    let door = DOOR.replace("guard?.hit(5); // «é» 😀", "guard?.hi");
    let mut editor = Editor::start("suggest", &[("enemy.ember", ENEMY)]);
    editor.open("door.ember", &door);
    let position = editor.at("door.ember", &door, "\n}");
    let items = editor.ask("textDocument/completion", position);
    let labels: Vec<&str> = items.get("items").list().iter().filter_map(|i| i.get("label").text()).collect();
    assert!(labels.iter().any(|l| l.starts_with("hit")), "{labels:?}");
    let whole = Positions::of(&door).range(Span { start: 0, end: door.len() as u32 });
    let question = object([("textDocument", editor.document("door.ember")), ("range", whole), ("context", object([]))]);
    let actions = editor.ask("textDocument/codeAction", question);
    assert!(actions.list().iter().all(|a| !a.get("edit").is_null()), "{actions}");
    let colours = editor.ask("textDocument/semanticTokens/full", object([("textDocument", editor.document("door.ember"))]));
    assert!(colours.get("data").list().len() > 20);
}

#[test]
fn sees_what_other_programs_change() {
    let mut editor = Editor::start("disk", &[("enemy.ember", ENEMY), ("door.ember", DOOR)]);
    editor.open("door.ember", DOOR);
    assert!(!editor.ask("textDocument/hover", editor.at("door.ember", DOOR, "hit")).is_null());
    std::fs::write(editor.folder.join("enemy.ember"), ENEMY.replace("hit(int power)", "hit_hard(int power)")).unwrap();
    editor.waits_for("door.ember", |m| m.iter().any(|m| m.contains("hit")));
    // Closing a file without saving gives back what is on disk.
    editor.open("enemy.ember", ENEMY);
    editor.waits_for("door.ember", |m| m.is_empty());
    let document = editor.document("enemy.ember");
    editor.tell("textDocument/didClose", object([("textDocument", document)]));
    editor.waits_for("door.ember", |m| m.iter().any(|m| m.contains("hit")));
    std::fs::remove_file(editor.folder.join("enemy.ember")).unwrap();
    editor.waits_for("door.ember", |m| m.iter().any(|m| m.contains("Enemy") && !m.contains("hit")));
}

#[test]
fn stops_when_asked() {
    let mut editor = Editor::start("stop", &[("enemy.ember", ENEMY)]);
    assert!(editor.ask("shutdown", Json::Null).is_null());
    editor.tell("exit", Json::Null);
    let mut rest = String::new();
    editor.output.read_to_string(&mut rest).unwrap();
}
