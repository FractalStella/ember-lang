//! Talks with an editor over the language server protocol: `ember editor` reads questions from its input and writes the
//! answers to its output. Everything that was typed meanwhile goes into the project first, then it is checked once, and then
//! the questions are answered.

mod answers;
pub mod files;

use super::View;
use super::json::Json;
use super::position::Positions;
use crate::check;
use crate::godot::Godot;
use crate::project::Project;
use crate::source::{Level, Problem};
use files::Files;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

/// How long nobody has to type before the slower hints are worked out.
const PAUSE: Duration = Duration::from_millis(300);
/// How often the game's folder is looked at for changes by other programs.
const LOOK: Duration = Duration::from_millis(1500);
/// No message is this long: its head was damaged.
const LONGEST: u64 = 1 << 28;

/// What the protocol calls a question that was taken back, one about a text that has changed since, and a mistake in here.
const CANCELLED: i32 = -32800;
const OLD: i32 = -32801;
const BROKEN: i32 = -32603;

/// Answers until the editor says to stop, or is gone.
pub fn run(input: impl Read + Send + 'static, output: impl Write) -> Result<(), String> {
    let (send, messages) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = std::io::BufReader::new(input);
        while let Some(message) = read_message(&mut input) {
            if send.send(message).is_err() {
                break;
            }
        }
    });
    let mut server = Server {
        messages,
        waiting: VecDeque::new(),
        output: Box::new(output),
        files: None,
        client: Json::Null,
        sent: HashMap::new(),
        note: RefCell::default(),
        stops: false,
    };
    server.work()
}

/// The next message, without its head. `None` when the editor is gone.
fn read_message(input: &mut impl BufRead) -> Option<Json> {
    loop {
        let mut length = 0;
        loop {
            let mut line = String::new();
            if input.read_line(&mut line).ok()? == 0 {
                return None;
            }
            let line = line.trim_end();
            if line.is_empty() {
                break;
            }
            // Looked for in the whole line: what is left of a damaged message can stand before it.
            const LENGTH: &str = "content-length:";
            if let Some(at) = line.to_ascii_lowercase().rfind(LENGTH) {
                length = line[at + LENGTH.len()..].trim().parse().ok().filter(|l| *l <= LONGEST).unwrap_or(0);
            }
        }
        let mut body = Vec::new();
        if input.take(length).read_to_end(&mut body).ok()? as u64 != length {
            return None;
        }
        // Something that isn't JSON is skipped: the next message can still be good.
        if let Some(message) = Json::read(&String::from_utf8_lossy(&body)) {
            return Some(message);
        }
    }
}

struct Server<'o> {
    messages: Receiver<Json>,
    /// Read, but not answered yet.
    waiting: VecDeque<Json>,
    output: Box<dyn Write + 'o>,
    files: Option<Files>,
    /// What the editor can do.
    client: Json,
    /// The problems the editor has for each file, so only what changed is sent.
    sent: HashMap<String, String>,
    /// What the user has to know besides the answer to a question.
    note: RefCell<Option<String>>,
    stops: bool,
}

/// Why a round of answers ended.
enum End {
    Changed,
    Stop,
}

/// A mistake in Ember itself may cost an answer, but never the whole editor side: the next letter that is typed can be fine.
fn safely<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
}

impl Server<'_> {
    fn work(&mut self) -> Result<(), String> {
        let godot = Godot::load();
        let mut project = Project::default();
        loop {
            self.gather()?;
            while let Some(message) = self.next_change()? {
                safely(|| self.change(&message, &mut project)).unwrap_or(Ok(()))?;
            }
            if let Some(files) = &mut self.files {
                safely(|| files.look(&mut project));
            }
            let checked = safely(|| check::check(&project, &godot));
            let view = checked.as_ref().map(View::new);
            if let Some(view) = &view {
                safely(|| self.send_problems(view, false)).unwrap_or(Ok(()))?;
            }
            if let End::Stop = self.answer(view.as_ref())? {
                return Ok(());
            }
        }
    }

    /// Reads everything that has come, without waiting. Questions that the editor takes back are gone.
    fn gather(&mut self) -> Result<(), String> {
        while let Ok(message) = self.messages.try_recv() {
            if message.get("method").text() != Some("$/cancelRequest") {
                self.waiting.push_back(message);
                continue;
            }
            let id = message.get("params").get("id").to_string();
            let taken_back = self.waiting.iter().position(|m| !m.get("id").is_null() && m.get("id").to_string() == id);
            if let Some(question) = taken_back.and_then(|i| self.waiting.remove(i)) {
                self.reply(&question, Err((CANCELLED, "taken back".into())))?;
            }
        }
        Ok(())
    }

    /// The next change of the project. Questions about the text as it was before are of no use to anybody any more.
    fn next_change(&mut self) -> Result<Option<Json>, String> {
        let Some(mut at) = self.waiting.iter().position(is_change) else { return Ok(None) };
        let file = |message: &Json| message.get("params").get("textDocument").get("uri").text().map(|t| t.to_string());
        let changed = file(&self.waiting[at]);
        for i in (0..at).rev() {
            if changed.is_some() && file(&self.waiting[i]) == changed {
                let question = self.waiting.remove(i).unwrap_or(Json::Null);
                self.reply(&question, Err((OLD, "the text has changed since".into())))?;
                at -= 1;
            }
        }
        Ok(self.waiting.remove(at))
    }

    /// Answers questions until something changes. There is no `view` when the check went wrong.
    fn answer(&mut self, view: Option<&View>) -> Result<End, String> {
        let mut has_hints = false;
        loop {
            self.gather()?;
            if self.waiting.iter().any(is_change) {
                return Ok(End::Changed);
            }
            let Some(message) = self.waiting.pop_front() else {
                match self.messages.recv_timeout(if has_hints { LOOK } else { PAUSE }) {
                    Ok(message) => self.waiting.push_back(message),
                    Err(RecvTimeoutError::Disconnected) => return Ok(End::Stop),
                    Err(RecvTimeoutError::Timeout) if !has_hints => {
                        view.and_then(|view| safely(|| self.send_problems(view, true))).unwrap_or(Ok(()))?;
                        has_hints = true;
                    }
                    Err(RecvTimeoutError::Timeout) if self.files.as_ref().is_some_and(|f| f.has_changed()) => return Ok(End::Changed),
                    Err(RecvTimeoutError::Timeout) => {}
                }
                continue;
            };
            let method = message.get("method").text().unwrap_or_default();
            match method {
                "exit" => return Ok(End::Stop),
                "shutdown" => self.stops = true,
                _ => {}
            }
            let went_wrong = || Err((BROKEN, "ember made a mistake here".to_string()));
            let answer = safely(|| self.ask(view, method, message.get("params"))).unwrap_or_else(went_wrong);
            self.reply(&message, answer)?;
            if let Some(note) = self.note.take() {
                self.tell("window/showMessage", Json::object([("type", 2.into()), ("message", note.into())]))?;
            }
        }
    }

    /// Answers a question. News from the editor needs no answer, and neither does an answer to what was never asked.
    fn reply(&mut self, question: &Json, answer: Result<Json, (i32, String)>) -> Result<(), String> {
        let id = question.get("id").clone();
        if id.is_null() || question.get("method").is_null() {
            return Ok(());
        }
        let reply = Json::object([("jsonrpc", "2.0".into()), ("id", id)]);
        self.send(&match answer {
            Ok(result) => reply.with("result", result),
            Err((code, message)) => reply.with("error", Json::object([("code", Json::Number(code.into())), ("message", message.into())])),
        })
    }

    fn send(&mut self, message: &Json) -> Result<(), String> {
        let body = message.to_string();
        let sent = write!(self.output, "Content-Length: {}\r\n\r\n{body}", body.len()).and_then(|()| self.output.flush());
        sent.map_err(|e| format!("the editor is gone: {e}"))
    }

    fn tell(&mut self, method: &str, params: Json) -> Result<(), String> {
        self.send(&Json::object([("jsonrpc", "2.0".into()), ("method", method.into()), ("params", params)]))
    }

    /// Something that changes the project: its folder, or the text of a file.
    fn change(&mut self, message: &Json, project: &mut Project) -> Result<(), String> {
        let params = message.get("params");
        if message.get("method").text() == Some("initialize") {
            self.client = params.get("capabilities").clone();
            let folder = params.get("workspaceFolders").list().first().map(|f| f.get("uri"));
            let folder = folder.and_then(|f| f.text()).or(params.get("rootUri").text()).and_then(files::path_of);
            self.reply(message, Ok(self.offers()))?;
            let Some(folder) = folder else { return Ok(()) };
            match Project::load(Path::new(&folder)) {
                Ok(loaded) => *project = loaded,
                Err(error) => self.tell("window/showMessage", Json::object([("type", 1.into()), ("message", error.into())]))?,
            }
            self.files = Some(Files::new(folder));
            return Ok(());
        }
        if let Some(files) = &mut self.files {
            files.change(message.get("method").text().unwrap_or_default(), params, project);
        }
        Ok(())
    }

    /// Sends the problems of every file where they changed. The hints need a look at the whole project, so they come later.
    fn send_problems(&mut self, view: &View, with_hints: bool) -> Result<(), String> {
        let Some(files) = &self.files else { return Ok(()) };
        let sources = &view.world().project.sources;
        let open: Vec<usize> = (0..sources.len()).filter(|f| files.is_open(&sources[*f].path)).collect();
        let hints = if with_hints { view.could_be_private(&open) } else { Vec::new() };
        let mut news = Vec::new();
        for (file, source) in sources.iter().enumerate() {
            let problems = &view.checked.problems.files[file];
            let positions = Positions::of(&source.text);
            let mut list: Vec<Json> = problems.iter().map(|p| shown(&positions, p)).collect();
            for (_, span, message) in hints.iter().filter(|h| h.0 == file) {
                let hint = Json::object([("range", positions.range(*span)), ("severity", 4.into()), ("source", "ember".into())]);
                list.push(hint.with("code", "private").with("message", message.clone()));
            }
            news.push((source.path.clone(), Json::from(list)));
        }
        let gone: Vec<String> = self.sent.keys().filter(|p| !sources.iter().any(|s| s.path == **p)).cloned().collect();
        news.extend(gone.into_iter().map(|path| (path, Json::List(Vec::new()))));
        // The file that is being worked on comes first.
        news.sort_by_key(|(path, _)| !files.is_open(path));
        let news: Vec<(String, Json, Json)> = news.into_iter().map(|(path, list)| (path.clone(), files.uri(&path), list)).collect();
        for (path, uri, list) in news {
            let text = list.to_string();
            let before = self.sent.get(&path).map_or("[]", |s| s.as_str());
            // While hints are on their way, those from before are still right most of the time.
            if before == text || (!with_hints && without_hints(before) == text) {
                continue;
            }
            self.sent.insert(path, text);
            self.tell("textDocument/publishDiagnostics", Json::object([("uri", uri), ("diagnostics", list)]))?;
        }
        Ok(())
    }
}

/// The same problems with the hints left out.
fn without_hints(sent: &str) -> String {
    match Json::read(sent) {
        Some(Json::List(list)) => Json::List(list.into_iter().filter(|p| p.get("severity").number() != Some(4)).collect()).to_string(),
        _ => String::new(),
    }
}

fn is_change(message: &Json) -> bool {
    let changes =
        ["initialize", "textDocument/didOpen", "textDocument/didChange", "textDocument/didClose", "workspace/didChangeWatchedFiles"];
    message.get("method").text().is_some_and(|m| changes.contains(&m))
}

/// A problem as the editor wants it.
fn shown(positions: &Positions, problem: &Problem) -> Json {
    let severity = if problem.is_error() { 1 } else { 2 };
    let shown = Json::object([
        ("range", positions.range(problem.span)),
        ("severity", severity.into()),
        ("source", "ember".into()),
        ("message", problem.message.as_str().into()),
    ]);
    let Level::Warning(name) = problem.level else { return shown };
    let shown = shown.with("code", name);
    // Faded instead of underlined.
    if matches!(name, "unused" | "unreachable") { shown.with("tags", vec![1]) } else { shown }
}
