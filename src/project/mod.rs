//! Everything in a game's folder that the compiler looks at: scripts, scenes and settings.

pub mod gdscript;
pub mod scene;
pub mod settings;

use crate::parser::{self, Parsed};
use crate::source::Lines;
use gdscript::Script;
use scene::Scene;
use settings::Settings;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The settings file: Forge's name for it, then Godot's.
const SETTINGS: [&str; 2] = ["game.kgame", "project.godot"];

/// An `.ember` file.
#[derive(Clone)]
pub struct Source {
    /// `res://enemies/zombie.ember`
    pub path: String,
    pub text: String,
    pub lines: Lines,
    pub parsed: Parsed,
}

impl Source {
    pub fn new(path: &str, text: String) -> Source {
        Source { path: path.to_string(), lines: Lines::of(&text), parsed: parser::parse(&text), text }
    }

    /// `zombie.ember`, as messages show it.
    pub fn short_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

#[derive(Clone, Default)]
pub struct Project {
    pub sources: Vec<Source>,
    pub scripts: BTreeMap<String, Script>,
    pub scenes: BTreeMap<String, Scene>,
    /// What each `.tres` holds: Godot's class, and the script it uses.
    pub resources: BTreeMap<String, (String, Option<String>)>,
    pub settings: Settings,
    /// The text of the settings and of every script and scene that isn't Ember's: the editor looks for names in them.
    pub texts: BTreeMap<String, String>,
    /// Every file, to know whether `load("res://...")` can work.
    pub files: BTreeSet<String>,
}

impl Project {
    pub fn load(root: &Path) -> Result<Project, String> {
        if !root.is_dir() {
            return Err(format!("{} isn't a folder", root.display()));
        }
        if !SETTINGS.iter().any(|s| root.join(s).is_file()) {
            return Err(format!("{} isn't a game: it has no {}", root.display(), SETTINGS.join(" or ")));
        }
        let mut paths = Vec::new();
        list_files(root, &mut paths).map_err(|e| format!("can't read {}: {e}", root.display()))?;
        paths.sort();
        let mut project = Project::default();
        for path in paths {
            let short = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            let read =
                || std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned()).map_err(|e| format!("can't read {short}: {e}"));
            let text = if wants_text(&short) { read()? } else { String::new() };
            project.add(&short, text);
        }
        Ok(project)
    }

    /// Adds or replaces a file. `path` counts from the game's folder.
    pub fn add(&mut self, path: &str, text: String) {
        let full = format!("res://{path}");
        // What it was before says nothing about what it is now: a C# class can lose its `[GlobalClass]`.
        self.scripts.remove(&full);
        self.resources.remove(&full);
        if !path.ends_with(".ember") && wants_text(path) {
            self.texts.insert(full.clone(), text.clone());
        }
        match path.rsplit('.').next().unwrap_or("") {
            "ember" => {
                let source = Source::new(&full, text);
                match self.sources.iter_mut().find(|s| s.path == full) {
                    Some(old) => *old = source,
                    None => self.sources.push(source),
                }
            }
            "gd" => _ = self.scripts.insert(full.clone(), gdscript::read(&text)),
            "cs" => _ = gdscript::read_csharp(path, &text).map(|script| self.scripts.insert(full.clone(), script)),
            "tres" => _ = scene::read_resource(&text).map(|found| self.resources.insert(full.clone(), found)),
            "tscn" => _ = self.scenes.insert(full.clone(), scene::read(&text)),
            _ if SETTINGS.contains(&path) => self.settings = settings::read(&text),
            _ => {}
        }
        self.files.insert(full);
    }

    /// Forgets a file that is gone.
    pub fn remove(&mut self, path: &str) {
        let full = format!("res://{path}");
        self.sources.retain(|s| s.path != full);
        self.scripts.remove(&full);
        self.scenes.remove(&full);
        self.resources.remove(&full);
        self.texts.remove(&full);
        self.files.remove(&full);
        if SETTINGS.contains(&path) {
            let left = SETTINGS.iter().find_map(|s| self.texts.get(&format!("res://{s}")));
            self.settings = left.map(|text| settings::read(text)).unwrap_or_default();
        }
    }
}

pub fn wants_text(path: &str) -> bool {
    matches!(path.rsplit('.').next(), Some("ember" | "gd" | "cs" | "tscn" | "tres")) || SETTINGS.contains(&path)
}

/// Every file of the game. Skips what Godot skips: hidden folders and those with a `.gdignore`.
pub fn list_files(folder: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if folder.join(".gdignore").exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if entry.file_type()?.is_dir() {
            list_files(&entry.path(), out)?;
        } else {
            out.push(entry.path());
        }
    }
    Ok(())
}
