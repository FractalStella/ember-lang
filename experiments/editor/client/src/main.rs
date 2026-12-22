//! Drives Kiln's own language server client against `ember editor`, as its code editor would.
#![allow(dead_code, unused_imports)]
use std::{path::PathBuf, process::Command, time::Duration};

include!(concat!(env!("OUT_DIR"), "/kiln.rs"));

// The few things the client takes from the rest of Kiln.
pub struct Setup {
    pub root: PathBuf,
}
impl Setup {
    pub fn command(&self) -> Command {
        unreachable!("C# only")
    }
    pub fn language_server(&self) -> PathBuf {
        unreachable!("C# only")
    }
}
pub mod quiet_command {
    pub fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
        std::process::Command::new(program)
    }
}
pub mod ui {
    pub mod code {
        pub use crate::text;
    }
}

use csharp::server::{Reply, Server};

fn wait(server: &mut Server, wanted: impl Fn(&Reply) -> bool) -> Option<Reply> {
    for _ in 0..200 {
        if let Some(reply) = server.poll().into_iter().find(|r| wanted(r) || matches!(r, Reply::Failed { .. })) {
            return Some(reply);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

/// What a wrong script or an answer that is not there would leave empty.
fn say(what: &str, answer: impl std::fmt::Debug) {
    println!("{what}: {answer:?}");
}

fn main() {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let (program, project) = (args[0].canonicalize().unwrap(), args[1].canonicalize().unwrap());
    let open = project.join("zombie.ember");
    let good = std::fs::read_to_string(&open).unwrap();
    let text = good.replace("return attack(", "return atack(");
    assert_ne!(text, good);
    let place = |text: &str, line: &str, word: &str| {
        let at = text.lines().position(|l| l.contains(line)).unwrap_or_else(|| panic!("no line {line}"));
        (at, text.lines().nth(at).unwrap().find(word).unwrap())
    };

    // What Kiln's language table (src/lang/servers.rs) would pass for one `Spec` entry with exts: ["ember"].
    let mut server = Server::start_generic(program, vec!["editor".into()], project, "ember", "Ember", || {});
    server.sync(&open, &text);
    while server.marks(&open).is_empty() {
        wait(&mut server, |_| false);
    }
    say("problems", server.marks(&open).iter().map(|m| format!("{}: {}", m.line + 1, m.message)).collect::<Vec<_>>());

    let (line, column) = place(&text, "return atack(", "atack");
    server.actions(&open, line, column);
    if let Some(Reply::Actions { actions, .. }) = wait(&mut server, |r| matches!(r, Reply::Actions { .. })) {
        say("quick fixes", actions.iter().map(|a| a["title"].as_str().unwrap()).collect::<Vec<_>>());
        server.run_action(&actions[0]);
        if let Some(Reply::Applied { edits, .. }) = wait(&mut server, |r| matches!(r, Reply::Applied { .. })) {
            say("the first one changes", edits.iter().map(|(f, e)| (f.file_name().unwrap(), e.len())).collect::<Vec<_>>());
        }
    }
    server.complete(&open, line, column + 3, 0, None);
    if let Some(Reply::Completion { items, .. }) = wait(&mut server, |r| matches!(r, Reply::Completion { .. })) {
        say("suggestions for `ata`", items.iter().map(|i| &i.label).take(4).collect::<Vec<_>>());
    }

    let start = std::time::Instant::now();
    server.sync(&open, &good);
    while !server.marks(&open).is_empty() && start.elapsed().as_secs() < 5 {
        server.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("problems after fixing the typo: {} ({} ms)", server.marks(&open).len(), start.elapsed().as_millis());

    let (line, column) = place(&good, "void attack(", "attack");
    server.hover(&open, line, column, (0, 0));
    if let Some(Reply::Hover { text, .. }) = wait(&mut server, |r| matches!(r, Reply::Hover { .. })) {
        say("tooltip", text);
    }
    server.references(&open, line, column, "attack");
    if let Some(Reply::References { spots, .. }) = wait(&mut server, |r| matches!(r, Reply::References { .. })) {
        say("used at", spots.iter().map(|s| s.line + 1).collect::<Vec<_>>());
    }
    server.rename(&open, line, column, "bite");
    if let Some(Reply::Renamed { edits }) = wait(&mut server, |r| matches!(r, Reply::Renamed { .. })) {
        say("rename changes", edits.iter().map(|(f, e)| (f.file_name().unwrap(), e.len())).collect::<Vec<_>>());
    }
    server.rename(&open, line, column, "while");
    if let Some(Reply::Failed { message, .. }) = wait(&mut server, |_| false) {
        say("rename to a word of the language", message);
    }
    let (line, column) = place(&good, "return attack(", "attack");
    server.definition(&open, line, column, false);
    if let Some(Reply::Definition { spots, .. }) = wait(&mut server, |r| matches!(r, Reply::Definition { .. })) {
        say("Ctrl+Click", spots.iter().map(|s| (s.file.file_name().unwrap(), s.line + 1)).collect::<Vec<_>>());
    }
    server.format(&open, 4);
    if let Some(Reply::Formatted { edits, .. }) = wait(&mut server, |r| matches!(r, Reply::Formatted { .. })) {
        say("format changes", edits.len());
    }
    server.symbols("zom");
    if let Some(Reply::Symbols { items, .. }) = wait(&mut server, |r| matches!(r, Reply::Symbols { .. })) {
        say("search for zom", items.iter().map(|i| &i.0).collect::<Vec<_>>());
    }
    server.semantic_tokens(&open, 1);
    if let Some(Reply::Tokens { spans, .. }) = wait(&mut server, |r| matches!(r, Reply::Tokens { .. })) {
        let kinds: std::collections::BTreeSet<&str> = spans.iter().map(|s| s.3.as_str()).collect();
        println!("colours: {} words, {kinds:?}", spans.len());
    }
}
