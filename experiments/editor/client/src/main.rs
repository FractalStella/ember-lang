//! Drives Kiln's own language server client against ember_server.py, as its code editor would.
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
        if let Some(reply) = server.poll().into_iter().find(&wanted) {
            return Some(reply);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    None
}

fn main() {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let (program, project) = (args[0].clone(), args[1].canonicalize().unwrap());
    let open = project.join("zombie.ember");
    let other = project.join("door.ember");
    let mut text = std::fs::read_to_string(&open).unwrap();

    // What Kiln's language table (src/lang/servers.rs) would pass for one `Spec` entry with exts: ["ember"].
    let mut server = Server::start_generic("python3".into(), vec![program.display().to_string()], project, "ember", "Ember", || {});
    server.sync(&open, &text);
    wait(&mut server, |_| false);
    println!("errors: {:?}", server.marks(&open).iter().map(|m| format!("{}: {}", m.line + 1, m.message)).collect::<Vec<_>>());
    println!("errors in a file that is not open: {:?}", server.marks(&other).len());

    let line = text.lines().position(|l| l.trim() == "go Idle;").unwrap();
    let column = text.lines().nth(line).unwrap().find("Idle").unwrap();
    server.complete(&open, line, column, 0, None);
    if let Some(Reply::Completion { items, .. }) = wait(&mut server, |r| matches!(r, Reply::Completion { .. })) {
        println!("suggestions after `go `: {:?}", items.iter().map(|i| &i.label).collect::<Vec<_>>());
    }
    server.definition(&open, line, column, false);
    if let Some(Reply::Definition { spots, .. }) = wait(&mut server, |r| matches!(r, Reply::Definition { .. })) {
        println!("Ctrl+Click on Idle: {:?}", spots.iter().map(|s| (s.file.file_name().unwrap().to_owned(), s.line + 1)).collect::<Vec<_>>());
    }
    let after = text.lines().position(|l| l.contains("after ")).unwrap();
    server.hover(&open, after, text.lines().nth(after).unwrap().find("after").unwrap(), (0, 0));
    if let Some(Reply::Hover { text, .. }) = wait(&mut server, |r| matches!(r, Reply::Hover { .. })) {
        println!("tooltip on after: {text:?}");
    }
    server.semantic_tokens(&open, 1);
    if let Some(Reply::Tokens { spans, .. }) = wait(&mut server, |r| matches!(r, Reply::Tokens { .. })) {
        println!("colours: {} spans, first {:?}", spans.len(), &spans[..3]);
    }

    text = text.replace("grwol();", "growl();");
    server.sync(&open, &text);
    let start = std::time::Instant::now();
    while !server.marks(&open).is_empty() && start.elapsed().as_secs() < 5 {
        server.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("errors after fixing the typo: {} ({} ms)", server.marks(&open).len(), start.elapsed().as_millis());
}
