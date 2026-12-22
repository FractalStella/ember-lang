//! The files of the game, as they are on disk and as they are in the editor.

use crate::editor::json::Json;
use crate::editor::position::Positions;
use crate::project::{Project, list_files, wants_text};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// When a file was last written, and its size.
type Stamp = (Option<SystemTime>, u64);

pub struct Files {
    root: PathBuf,
    /// The files open in the editor, by their `res://` path: how the editor names them, and their text.
    open: HashMap<String, (String, String)>,
    stamps: BTreeMap<String, Stamp>,
}

impl Files {
    pub fn new(root: PathBuf) -> Files {
        let stamps = stamps(&root);
        Files { root, open: HashMap::new(), stamps }
    }

    pub fn is_open(&self, path: &str) -> bool {
        self.open.contains_key(path)
    }

    /// The name an editor has for a file.
    pub fn uri(&self, path: &str) -> Json {
        let on_disk = || uri_of(&self.root.join(path.trim_start_matches("res://")));
        self.open.get(path).map_or_else(on_disk, |(uri, _)| uri.clone()).into()
    }

    /// The `res://` path of a file of this game.
    pub fn path(&self, uri: &str) -> Option<String> {
        if let Some((path, _)) = self.open.iter().find(|(_, (open, _))| open == uri) {
            return Some(path.clone());
        }
        let path = path_of(uri)?;
        let inside = path.strip_prefix(&self.root).ok().map(|p| p.to_path_buf()).or_else(|| {
            // Windows doesn't care about big and small letters: `c:` is `C:`.
            let (path, root) = (path.to_string_lossy().replace('\\', "/"), self.root.to_string_lossy().replace('\\', "/"));
            let same = cfg!(windows) && path.get(..root.len()).is_some_and(|p| p.eq_ignore_ascii_case(&root));
            same.then(|| PathBuf::from(path[root.len()..].trim_start_matches('/')))
        })?;
        Some(format!("res://{}", inside.to_string_lossy().replace('\\', "/")))
    }

    pub fn change(&mut self, method: &str, params: &Json, project: &mut Project) {
        let document = params.get("textDocument");
        let Some(uri) = document.get("uri").text() else {
            return; // Files that changed on disk: `look` finds them.
        };
        let Some(path) = self.path(uri) else { return };
        let short = path.trim_start_matches("res://").to_string();
        match method {
            "textDocument/didOpen" => {
                let text = document.get("text").text().unwrap_or_default().to_string();
                self.open.insert(path, (uri.to_string(), text.clone()));
                project.add(&short, text);
            }
            "textDocument/didChange" => {
                let Some((_, text)) = self.open.get_mut(&path) else { return };
                for change in params.get("contentChanges").list() {
                    let new = change.get("text").text().unwrap_or_default();
                    let range = change.get("range");
                    if range.is_null() {
                        *text = new.to_string();
                    } else {
                        let span = Positions::of(text).span(range);
                        text.replace_range(span.start as usize..span.end as usize, new);
                    }
                }
                project.add(&short, text.clone());
            }
            "textDocument/didClose" => {
                self.open.remove(&path);
                self.read(&short, project);
            }
            _ => {}
        }
    }

    /// Reads a file from disk again.
    fn read(&self, short: &str, project: &mut Project) {
        let path = self.root.join(short);
        if !path.is_file() {
            return project.remove(short);
        }
        let text = if wants_text(short) { std::fs::read(&path).unwrap_or_default() } else { Vec::new() };
        project.add(short, String::from_utf8_lossy(&text).into_owned());
    }

    pub fn has_changed(&self) -> bool {
        stamps(&self.root) != self.stamps
    }

    /// Reads what other programs changed. A file that is open in the editor is as it is there.
    pub fn look(&mut self, project: &mut Project) {
        let now = stamps(&self.root);
        for short in self.stamps.keys().chain(now.keys()) {
            if now.get(short) != self.stamps.get(short) && !self.is_open(&format!("res://{short}")) {
                self.read(short, project);
            }
        }
        self.stamps = now;
    }
}

fn stamps(root: &Path) -> BTreeMap<String, Stamp> {
    let mut paths = Vec::new();
    // A folder that can't be read has nothing that changed.
    _ = list_files(root, &mut paths);
    let stamp = |path: PathBuf| {
        let short = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        let found = path.metadata().ok();
        (short, (found.as_ref().and_then(|m| m.modified().ok()), found.map_or(0, |m| m.len())))
    };
    paths.into_iter().map(stamp).collect()
}

pub fn uri_of(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let start = if text.starts_with('/') { "file://" } else { "file:///" };
    let mut out = start.to_string();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-_.~:".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub fn path_of(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < raw.len() {
        let code = raw.get(at + 1..at + 3).filter(|_| raw[at] == b'%').and_then(|c| std::str::from_utf8(c).ok());
        let code = code.and_then(|c| u8::from_str_radix(c, 16).ok());
        out.push(code.unwrap_or(raw[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    let text = String::from_utf8(out).ok()?;
    // `/C:/games` is `C:/games`.
    let has_drive = text.as_bytes().get(2) == Some(&b':');
    Some(PathBuf::from(if has_drive { &text[1..] } else { &text }))
}
