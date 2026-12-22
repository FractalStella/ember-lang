//! Talks with an editor over the language server protocol: `ember editor` reads questions from its input and writes the
//! answers to its output. The project is checked again after each change, before anything is answered.

mod answers;
mod files;

use super::View;
use super::json::Json;
use super::position::Positions;
use crate::check;
use crate::godot::Godot;
use crate::project::Project;
use crate::source::{Level, Problem};
use files::Files;
use std::collections::HashMap;
use std::io::{BufRead, Read, Write};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

/// How long nobody has to type before the slower hints are worked out.
const PAUSE: Duration = Duration::from_millis(300);
/// How often the game's folder is looked at for changes by other programs.
const LOOK: Duration = Duration::from_millis(1500);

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
    let mut server =
        Server { messages, held: None, output: Box::new(output), files: None, client: Json::Null, sent: HashMap::new(), stops: false };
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
            if let Some((name, value)) = line.split_once(':')
                && name.eq_ignore_ascii_case("Content-Length")
            {
                length = value.trim().parse().ok()?;
            }
        }
        let mut body = vec![0; length];
        input.read_exact(&mut body).ok()?;
        // Something that isn't JSON is skipped: the next message can still be good.
        if let Some(message) = Json::read(&String::from_utf8_lossy(&body)) {
            return Some(message);
        }
    }
}

struct Server<'o> {
    messages: Receiver<Json>,
    /// Read, but not answered yet.
    held: Option<Json>,
    output: Box<dyn Write + 'o>,
    files: Option<Files>,
    /// What the editor can do.
    client: Json,
    /// The problems the editor has for each file, so only what changed is sent.
    sent: HashMap<String, String>,
    stops: bool,
}

/// Why a round of answers ended.
enum End {
    Changed(Json),
    OnDisk,
    Stop,
}

impl Server<'_> {
    fn work(&mut self) -> Result<(), String> {
        let godot = Godot::load();
        let mut project = Project::default();
        loop {
            let end = {
                let checked = check::check(&project, &godot);
                let view = View::new(&checked);
                self.send_problems(&view, false)?;
                self.answer(&view)?
            };
            match end {
                End::Stop => return Ok(()),
                End::OnDisk => {}
                End::Changed(message) => self.change(&message, &mut project)?,
            }
            // Everything that was typed meanwhile, before checking again.
            while self.held.is_none()
                && let Ok(message) = self.messages.try_recv()
            {
                if is_change(&message) {
                    self.change(&message, &mut project)?;
                } else {
                    self.held = Some(message);
                }
            }
            if let Some(files) = &mut self.files {
                files.look(&mut project);
            }
        }
    }

    /// Answers questions until something changes.
    fn answer(&mut self, view: &View) -> Result<End, String> {
        let mut has_hints = false;
        loop {
            let wait = if has_hints { LOOK } else { PAUSE };
            let message = match self.held.take().map_or_else(|| self.messages.recv_timeout(wait), Ok) {
                Ok(message) => message,
                Err(RecvTimeoutError::Disconnected) => return Ok(End::Stop),
                Err(RecvTimeoutError::Timeout) if !has_hints => {
                    self.send_problems(view, true)?;
                    has_hints = true;
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {
                    if self.files.as_ref().is_some_and(|f| f.has_changed()) {
                        return Ok(End::OnDisk);
                    }
                    continue;
                }
            };
            if is_change(&message) {
                return Ok(End::Changed(message));
            }
            let method = message.get("method").text().unwrap_or_default();
            match method {
                "exit" => return Ok(End::Stop),
                "shutdown" => self.stops = true,
                _ => {}
            }
            let id = message.get("id").clone();
            if id.is_null() || method.is_empty() {
                continue; // News, or an answer to a question that was never asked.
            }
            let answer = Json::object([("jsonrpc", "2.0".into()), ("id", id)]);
            let answer = match self.ask(view, method, message.get("params")) {
                Ok(result) => answer.with("result", result),
                Err((code, message)) => {
                    answer.with("error", Json::object([("code", Json::Number(code.into())), ("message", message.into())]))
                }
            };
            self.send(&answer)?;
        }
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
            let answer = Json::object([("jsonrpc", "2.0".into()), ("id", message.get("id").clone()), ("result", self.offers())]);
            self.send(&answer)?;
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
