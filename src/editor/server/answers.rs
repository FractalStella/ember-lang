//! Each question of the protocol, answered by the `View`.

use super::{BROKEN, Server, files::Files};
use crate::editor::coloured::{Block, BlockKind};
use crate::editor::colours::{COLOURS, Colour};
use crate::editor::find::{Rename, Target};
use crate::editor::fixes::Fix;
use crate::editor::json::Json;
use crate::editor::names::Thing;
use crate::editor::outline::{self, Entry};
use crate::editor::paused::{Frame, Group, Shown};
use crate::editor::position::Positions;
use crate::editor::suggest::{Item, Kind};
use crate::editor::{Edit, Spot, View, help};
use crate::source::{Lines, Span};
use std::collections::BTreeMap;

/// What the protocol calls a question that can't be answered now, and one nobody knows.
const FAILED: i32 = -32803;
const UNKNOWN: i32 = -32601;
const NOT_READY: i32 = -32002;

type Answer = Result<Json, (i32, String)>;

/// A question about a place in a file.
struct At<'q, 'v, 'p> {
    files: &'q Files,
    view: &'q View<'v, 'p>,
    path: String,
    at: u32,
}

impl Server<'_> {
    /// What this server can do.
    pub(super) fn offers(&self) -> Json {
        let yes = || Json::Bool(true);
        let words = |list: &[&str]| Json::from(list.to_vec());
        let colours: Vec<&str> = COLOURS.iter().map(|c| self.colour_name(c.0)).collect();
        let legend = Json::object([("tokenTypes", colours.into()), ("tokenModifiers", Json::List(Vec::new()))]);
        let offers = Json::object([
            ("textDocumentSync", Json::object([("openClose", yes()), ("change", 2.into())])),
            (
                "completionProvider",
                Json::object([("triggerCharacters", words(&[".", "$", "%", "\"", "/", " ", "'"])), ("resolveProvider", yes())]),
            ),
            ("signatureHelpProvider", Json::object([("triggerCharacters", words(&["(", ","]))])),
            ("hoverProvider", yes()),
            ("definitionProvider", yes()),
            ("implementationProvider", yes()),
            ("referencesProvider", yes()),
            ("documentHighlightProvider", yes()),
            ("renameProvider", Json::object([("prepareProvider", yes())])),
            ("documentSymbolProvider", yes()),
            ("workspaceSymbolProvider", yes()),
            ("codeActionProvider", Json::object([("codeActionKinds", words(&["quickfix", "source.organizeImports"]))])),
            ("documentFormattingProvider", yes()),
            ("documentRangeFormattingProvider", yes()),
            ("semanticTokensProvider", Json::object([("legend", legend), ("full", yes())])),
        ]);
        Json::object([("capabilities", offers), ("serverInfo", Json::object([("name", "ember".into())]))])
    }

    /// Ember's own name for a colour, when the editor says that it knows it.
    fn colour_name(&self, colour: Colour) -> &'static str {
        let known = self.client.get("textDocument").get("semanticTokens").get("tokenTypes").list();
        let (_, own, plain) = COLOURS.iter().find(|c| c.0 == colour).expect("every colour has a name");
        if known.iter().any(|k| k.text() == Some(own)) { own } else { plain }
    }

    pub(super) fn ask(&self, view: Option<&View>, method: &str, params: &Json) -> Answer {
        match method {
            "shutdown" => return Ok(Json::Null),
            "completionItem/resolve" => return Ok(params.clone()),
            // News: what matters of it was looked at before.
            "" | "initialized" | "exit" => return Ok(Json::Null),
            "ember/help" => {
                let page = params.get("word").text().and_then(help::page);
                return Ok(page.into());
            }
            _ if self.stops => return Err((NOT_READY, "the editor said to stop".into())),
            _ => {}
        }
        let Some(files) = &self.files else { return Err((NOT_READY, "no game is open".into())) };
        let Some(view) = view else { return Err((BROKEN, "ember made a mistake in this project".into())) };
        match method {
            "workspace/symbol" => return Ok(symbols(files, view, params.get("query").text().unwrap_or_default())),
            "ember/calls" => return Ok(calls(view, params)),
            "ember/evaluate" => {
                let text = params.get("text").text().unwrap_or_default();
                return Ok(match view.evaluate(&frame(params.get("call")), text) {
                    Ok(code) => Json::object([("code", code.into())]),
                    Err(why) => Json::object([("why", why.into())]),
                });
            }
            "ember/variables" => return Ok(variables(view, params)),
            _ => {}
        }
        let document = params.get("textDocument");
        if document.is_null() {
            return Err((UNKNOWN, format!("{method} isn't something ember knows")));
        }
        let path = document.get("uri").text().and_then(|uri| files.path(uri));
        let Some((path, text)) = path.and_then(|p| view.text(&p).map(|text| (p, text))) else { return Ok(Json::Null) };
        let positions = Positions::of(text);
        let at = At { files, view, at: positions.at(params.get("position")), path };
        let Some(answer) = at.about_any_file(method, params, &positions, self) else {
            let Some(file) = view.file(&at.path) else { return Ok(Json::Null) };
            return at.about_script(method, file, params, &positions, self);
        };
        answer
    }
}

/// A part of what shows on hover, each piece with its text and the name of its colour.
fn block(block: &Block, server: &Server) -> Json {
    let kind = match block.kind {
        BlockKind::Code => "code",
        BlockKind::Text => "text",
        BlockKind::Error => "error",
        BlockKind::Warning => "warning",
        BlockKind::Hint => "hint",
    };
    let parts = block.parts.iter().map(|(text, colour)| {
        let part = Json::object([("text", text.as_str().into())]);
        if let Some(colour) = colour { part.with("colour", server.colour_name(*colour)) } else { part }
    });
    Json::object([("kind", kind.into()), ("parts", parts.collect::<Vec<Json>>().into())])
}

impl At<'_, '_, '_> {
    /// Questions that scenes and GDScript can be asked too.
    fn about_any_file(&self, method: &str, params: &Json, positions: &Positions, server: &Server) -> Option<Answer> {
        let (view, path) = (self.view, self.path.as_str());
        Some(Ok(match method {
            "textDocument/definition" => {
                let targets = view.definition(path, self.at);
                targets.into_iter().map(|t| self.target(t)).collect::<Vec<Json>>().into()
            }
            "textDocument/implementation" => self.implementations().into(),
            "textDocument/references" => {
                let with_definition = params.get("context").get("includeDeclaration").is_true();
                let thing = view.named_at(path, self.at).map(|n| n.thing.clone());
                let spots = thing.map(|t| view.references(&t, with_definition)).unwrap_or_default();
                self.locations(&spots).into()
            }
            "textDocument/documentHighlight" => {
                let thing = view.named_at(path, self.at).map(|n| n.thing.clone());
                let spots = thing.map(|t| view.references(&t, true)).unwrap_or_default();
                let here = spots.iter().filter(|s| s.path == path);
                here.map(|s| Json::object([("range", positions.range(s.span))])).collect::<Vec<Json>>().into()
            }
            "textDocument/prepareRename" => match view.can_rename(path, self.at) {
                Ok(named) => positions.range(named.span),
                Err(message) => return Some(Err((FAILED, message))),
            },
            "textDocument/rename" => match view.rename(path, self.at, params.get("newName").text().unwrap_or_default()) {
                Ok(rename) => self.rename(&rename, server),
                Err(message) => return Some(Err((FAILED, message))),
            },
            _ => return None,
        }))
    }

    fn about_script(&self, method: &str, file: usize, params: &Json, positions: &Positions, server: &Server) -> Answer {
        let (view, path) = (self.view, self.path.as_str());
        Ok(match method {
            "textDocument/completion" => {
                let is_space = params.get("context").get("triggerCharacter").text() == Some(" ");
                let (span, items) = if is_space { view.suggest_after_space(path, self.at) } else { view.suggest(path, self.at) };
                let range = positions.range(span);
                let items = items.iter().enumerate().map(|(i, item)| suggestion(item, i, &range, positions));
                Json::object([("isIncomplete", false.into()), ("items", items.collect::<Vec<Json>>().into())])
            }
            "textDocument/hover" => match view.tooltip(path, self.at) {
                None => Json::Null,
                Some(tooltip) => {
                    let formats = server.client.get("textDocument").get("hover").get("contentFormat").list();
                    let is_plain = !formats.iter().any(|f| f.text() == Some("markdown"));
                    let (code, text) = (&tooltip.code, &tooltip.text);
                    let value = if is_plain { format!("{code}\n{text}") } else { format!("```ember\n{code}\n```\n{text}") };
                    let kind = if is_plain { "plaintext" } else { "markdown" };
                    let contents = Json::object([("kind", kind.into()), ("value", value.trim_end().into())]);
                    Json::object([("contents", contents), ("range", positions.range(tooltip.span))])
                }
            },
            "ember/hover" => match view.pointed_at(file, self.at) {
                None => Json::Null,
                Some((span, blocks)) => {
                    let blocks: Vec<Json> = blocks.iter().map(|b| block(b, server)).collect();
                    Json::object([("range", positions.range(span)), ("blocks", blocks.into())])
                }
            },
            "textDocument/signatureHelp" => self.call_help(),
            "textDocument/documentSymbol" => outline_of(&view.outline(file), positions).into(),
            "textDocument/codeAction" => self.actions(file, params, positions),
            "textDocument/formatting" => edits(&view.format(file, None), positions),
            "textDocument/rangeFormatting" => edits(&view.format(file, Some(positions.span(params.get("range")))), positions),
            "textDocument/semanticTokens/full" => Json::object([("data", colours(&view.colours(file), positions).into())]),
            "ember/lines" => {
                let callback = |(line, name): (u32, String)| Json::object([("line", (line - 1).into()), ("name", name.into())]);
                let lines: Vec<u32> = view.lines_to_pause(file).iter().map(|l| l - 1).collect();
                let callbacks: Vec<Json> = view.callback_lines(file).into_iter().map(callback).collect();
                Json::object([("lines", lines.into()), ("callbacks", callbacks.into())])
            }
            "ember/breakpoint" => match view.breakpoint(file, params.get("line").number().unwrap_or(0) + 1) {
                Some(line) => (line - 1).into(),
                None => Json::Null,
            },
            _ => return Err((UNKNOWN, format!("{method} isn't something ember knows"))),
        })
    }

    fn target(&self, target: Target) -> Json {
        let nowhere = || Positions::of("").range(Span::default());
        match target {
            Target::Spot(spot) => self.locations(&[spot]).remove(0),
            Target::Godot(page) => Json::object([("uri", format!("godot:{page}").into()), ("range", nowhere())]),
            Target::Help(word) => Json::object([("uri", format!("ember:{word}").into()), ("range", nowhere())]),
        }
    }

    fn locations(&self, spots: &[Spot]) -> Vec<Json> {
        let mut texts: BTreeMap<&str, Positions> = BTreeMap::new();
        let mut out = Vec::new();
        for Spot { path, span } in spots {
            let positions = texts.entry(path).or_insert_with(|| Positions::of(self.view.text(path).unwrap_or_default()));
            out.push(Json::object([("uri", self.files.uri(path)), ("range", positions.range(*span))]));
        }
        out
    }

    /// The classes built on a class, or every version of a function.
    fn implementations(&self) -> Vec<Json> {
        let (view, world) = (self.view, self.view.world());
        let Some(named) = view.named_at(&self.path, self.at) else { return Vec::new() };
        let things: Vec<Thing> = match &named.thing {
            Thing::Class(class) => {
                world.scripts().filter(|(id, _)| id != class && world.is_built_on(*id, *class)).map(|(id, _)| Thing::Class(id)).collect()
            }
            other => view.family(other),
        };
        let spots: Vec<Spot> = things.iter().filter_map(|t| view.definition_of(t)).collect();
        self.locations(&spots)
    }

    /// Changes in several files, as one step to undo.
    fn changes(&self, edits_of: &BTreeMap<String, Vec<Edit>>) -> Json {
        let change = |(path, list): (&String, &Vec<Edit>)| {
            let positions = Positions::of(self.view.text(path).unwrap_or_default());
            (self.files.uri(path).text().unwrap_or_default().to_string(), edits(list, &positions))
        };
        Json::object([("changes", Json::Object(edits_of.iter().map(change).collect()))])
    }

    fn rename(&self, rename: &Rename, server: &Server) -> Json {
        let can_choose = !server.client.get("workspace").get("workspaceEdit").get("changeAnnotationSupport").is_null();
        if rename.unsure.is_empty() {
            return self.changes(&rename.sure);
        }
        // An editor that can't ask would change those too, so the user has to do it.
        if !can_choose {
            server.note.replace(Some(self.left_alone(rename)));
            return self.changes(&rename.sure);
        }
        let mut files: Vec<&String> = rename.sure.keys().chain(rename.unsure.keys()).collect();
        files.sort();
        files.dedup();
        let mut changes = Vec::new();
        for path in files {
            let positions = Positions::of(self.view.text(path).unwrap_or_default());
            let edits =
                |of: &BTreeMap<String, Vec<Edit>>| of.get(path).map(|list| edits(list, &positions).list().to_vec()).unwrap_or_default();
            let unsure = edits(&rename.unsure).into_iter().map(|edit| edit.with("annotationId", "unsure"));
            let all: Vec<Json> = edits(&rename.sure).into_iter().chain(unsure).collect();
            let document = Json::object([("uri", self.files.uri(path)), ("version", Json::Null)]);
            changes.push(Json::object([("textDocument", document), ("edits", all.into())]));
        }
        let unsure = Json::object([
            ("label", "Might be something else".into()),
            ("description", "The same name in a text, or in GDScript that doesn't say its type".into()),
            ("needsConfirmation", true.into()),
        ]);
        Json::object([("documentChanges", changes.into()), ("changeAnnotations", Json::object([("unsure", unsure)]))])
    }

    /// Names the places that a rename didn't change because they may be about something else.
    fn left_alone(&self, rename: &Rename) -> String {
        const MOST: usize = 5;
        let mut places = Vec::new();
        for (path, list) in &rename.unsure {
            let lines = Lines::of(self.view.text(path).unwrap_or_default());
            let place = |edit: &Edit| format!("{}:{}", path.trim_start_matches("res://"), lines.line(edit.span.start));
            places.extend(list.iter().map(place));
        }
        let more = if places.len() > MOST { format!(" and {} more", places.len() - MOST) } else { String::new() };
        places.truncate(MOST);
        format!("Not renamed, because it might be something else: {}{more}", places.join(", "))
    }

    fn call_help(&self) -> Json {
        let Some(help) = self.view.call_help(&self.path, self.at) else { return Json::Null };
        let shape = |shape: &crate::editor::call::Shape| {
            let parameters: Vec<Json> = shape.parameters.iter().map(|p| Json::object([("label", p.as_str().into())])).collect();
            let shown = Json::object([("label", shape.label.as_str().into()), ("parameters", parameters.into())]);
            if shape.doc.is_empty() { shown } else { shown.with("documentation", shape.doc.as_str()) }
        };
        Json::object([
            ("signatures", help.shapes.iter().map(shape).collect::<Vec<Json>>().into()),
            ("activeSignature", (help.shape as u32).into()),
            ("activeParameter", (help.parameter as u32).into()),
        ])
    }

    fn actions(&self, file: usize, params: &Json, positions: &Positions) -> Json {
        let span = positions.span(params.get("range"));
        let only = params.get("context").get("only").list();
        let wants = |kind: &str| only.is_empty() || only.iter().filter_map(|o| o.text()).any(|o| kind.starts_with(o));
        let action = |fix: &Fix, kind: &str| {
            Json::object([("title", fix.title.as_str().into()), ("kind", kind.into()), ("edit", self.changes(&fix.edits))])
        };
        let mut out = Vec::new();
        if wants("quickfix") {
            for (problem, fix) in self.view.fixes(&self.path, span) {
                out.push(action(&fix, "quickfix").with("diagnostics", vec![super::shown(positions, &problem)]));
            }
            let hints = self.view.could_be_private(&[file]).into_iter();
            for (_, at, _) in hints.filter(|(_, at, _)| at.start <= span.end && span.start <= at.end) {
                out.extend(self.view.private_fix(file, at).map(|fix| action(&fix, "quickfix")));
            }
        }
        // Only for who asks for it by name: it isn't about this place.
        if !only.is_empty() && wants("source.organizeImports") {
            out.extend(self.view.tidy_usings(&self.path).map(|fix| action(&fix, "source.organizeImports")));
        }
        out.into()
    }
}

fn edits(list: &[Edit], positions: &Positions) -> Json {
    let one = |edit: &Edit| Json::object([("range", positions.range(edit.span)), ("newText", edit.text.as_str().into())]);
    list.iter().map(one).collect::<Vec<Json>>().into()
}

fn suggestion(item: &Item, place: usize, range: &Json, positions: &Positions) -> Json {
    let kind: u32 = match item.kind {
        Kind::Function => 2,
        Kind::Field => 5,
        Kind::Variable => 6,
        Kind::Class => 7,
        Kind::Namespace => 9,
        Kind::Text => 12,
        Kind::Enum | Kind::State => 13,
        Kind::Word => 14,
        Kind::Whole => 15,
        Kind::File => 17,
        Kind::Node => 18,
        Kind::EnumValue => 20,
        Kind::Constant => 21,
        Kind::Signal => 23,
    };
    let edit = Json::object([("range", range.clone()), ("newText", item.text.as_str().into())]);
    let mut out = Json::object([
        ("label", item.label.as_str().into()),
        ("kind", kind.into()),
        ("sortText", format!("{place:05}").into()),
        ("textEdit", edit),
        ("insertText", item.text.as_str().into()),
    ]);
    if !item.detail.is_empty() {
        out = out.with("detail", item.detail.as_str());
    }
    if let Some(filter) = &item.filter {
        out = out.with("filterText", filter.as_str());
    }
    if !item.doc.is_empty() {
        out = out.with("documentation", item.doc.as_str());
    }
    if !item.edits.is_empty() {
        out = out.with("additionalTextEdits", edits(&item.edits, positions));
    }
    out
}

/// Five numbers for each coloured word: how far from the one before it, how long, and its colour.
fn colours(list: &[(Span, Colour)], positions: &Positions) -> Vec<u32> {
    let mut out = Vec::with_capacity(list.len() * 5);
    let (mut line, mut column) = (0, 0);
    for (span, colour) in list {
        let range = positions.range(*span);
        let number = |end: &str, what: &str| range.get(end).get(what).number().unwrap_or(0);
        let (new_line, start) = (number("start", "line"), number("start", "character"));
        let same_line = new_line == line;
        let index = COLOURS.iter().position(|c| c.0 == *colour).unwrap_or(0) as u32;
        out.extend([new_line - line, if same_line { start - column } else { start }, number("end", "character") - start, index, 0]);
        (line, column) = (new_line, start);
    }
    out
}

fn symbol_kind(kind: outline::Kind) -> u32 {
    match kind {
        outline::Kind::Region => 3,
        outline::Kind::Class => 5,
        outline::Kind::Function => 6,
        outline::Kind::State => 2,
        outline::Kind::Field => 8,
        outline::Kind::Constructor => 9,
        outline::Kind::Enum => 10,
        outline::Kind::Interface => 11,
        outline::Kind::Constant => 14,
        outline::Kind::Signal | outline::Kind::When => 24,
    }
}

fn outline_of(entries: &[Entry], positions: &Positions) -> Vec<Json> {
    let one = |entry: &Entry| {
        Json::object([
            ("name", entry.name.as_str().into()),
            ("kind", symbol_kind(entry.kind).into()),
            ("range", positions.range(entry.span)),
            ("selectionRange", positions.range(entry.name_span)),
            ("children", outline_of(&entry.inside, positions).into()),
        ])
    };
    entries.iter().map(one).collect()
}

/// A call as Godot's debugger gives it, so its line counts from 1.
fn frame(call: &Json) -> Frame {
    let text = |field: &str| call.get(field).text().unwrap_or_default().to_string();
    Frame { path: text("path"), line: call.get("line").number().unwrap_or(0), function: text("function") }
}

fn calls(view: &View, params: &Json) -> Json {
    let frames: Vec<Frame> = params.get("calls").list().iter().map(frame).collect();
    view.calls(&frames).into_iter().map(|name| name.map_or(Json::Null, |n| n.into())).collect::<Vec<Json>>().into()
}

fn variables(view: &View, params: &Json) -> Json {
    let text = |v: &Json, field: &str| v.get(field).text().unwrap_or_default().to_string();
    let given: Vec<(String, String)> = params.get("variables").list().iter().map(|v| (text(v, "name"), text(v, "value"))).collect();
    let shown = |v: &Shown| {
        let optional = |t: Option<&str>| t.map_or(Json::Null, |t| t.into());
        Json::object([
            ("raw", v.raw.as_str().into()),
            ("name", v.name.as_str().into()),
            ("type", v.ty.as_str().into()),
            ("value", optional(v.value.as_deref())),
            ("inside", optional(v.inside)),
        ])
    };
    let group = |g: &Group| {
        let variables: Vec<Json> = g.variables.iter().map(shown).collect();
        Json::object([("title", g.title.as_str().into()), ("variables", variables.into())])
    };
    view.variables(&frame(params.get("call")), &given).iter().map(group).collect::<Vec<Json>>().into()
}

/// Everything in the project whose name has these letters in it.
fn symbols(files: &Files, view: &View, query: &str) -> Json {
    fn collect(entries: &[Entry], inside: &str, query: &str, make: &mut dyn FnMut(&Entry, &str)) {
        for entry in entries {
            if entry.name.to_lowercase().contains(query) && !matches!(entry.kind, outline::Kind::Region | outline::Kind::When) {
                make(entry, inside);
            }
            collect(&entry.inside, &entry.name, query, make);
        }
    }
    const MOST: usize = 200;
    let mut out: Vec<Json> = Vec::new();
    for (file, source) in view.world().project.sources.iter().enumerate() {
        let positions = Positions::of(&source.text);
        collect(&view.outline(file), "", &query.to_lowercase(), &mut |entry, inside| {
            let place = Json::object([("uri", files.uri(&source.path)), ("range", positions.range(entry.name_span))]);
            let kind = symbol_kind(entry.kind);
            let found = Json::object([("name", entry.name.as_str().into()), ("kind", kind.into()), ("location", place)]);
            out.push(found.with("containerName", inside));
        });
    }
    out.truncate(MOST);
    out.into()
}
