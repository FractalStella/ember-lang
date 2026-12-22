//! Autoloads and input actions, from the project's settings file.

use std::collections::BTreeMap;

#[derive(Debug, Default, Clone)]
pub struct Settings {
    /// Name and path of the scripts and scenes that are always there.
    pub autoloads: BTreeMap<String, String>,
    pub inputs: Vec<String>,
    /// The groups known to the whole project.
    pub groups: Vec<String>,
    /// Warnings the project turned off or made stricter: `may_be_gone` is `off` or `error`.
    pub warnings: BTreeMap<String, String>,
}

pub fn read(text: &str) -> Settings {
    let mut settings = Settings::default();
    let mut section = "";
    for line in text.lines() {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name;
        } else if let Some((key, value)) = line.split_once('=') {
            let value = value.trim_matches('"');
            match section {
                // Without the `*` it has no name in scripts.
                "autoload" => {
                    if let Some(path) = value.strip_prefix('*') {
                        settings.autoloads.insert(key.to_string(), path.to_string());
                    }
                }
                "input" => settings.inputs.push(key.to_string()),
                "global_group" => settings.groups.push(key.trim_matches('"').to_string()),
                "ember" => {
                    if let Some(name) = key.strip_prefix("warnings/") {
                        settings.warnings.insert(name.to_string(), value.to_string());
                    }
                }
                _ => {}
            }
        }
    }
    settings
}
