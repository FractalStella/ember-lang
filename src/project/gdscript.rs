//! What Ember needs to know of GDScript and C# files: their classes, and the names and types in them. Not their code.

/// A class of a GDScript or C# file.
#[derive(Debug, Default, Clone)]
pub struct Script {
    /// Its `class_name`, or the name of a class inside another one.
    pub name: Option<String>,
    /// A class name, or the path of a script.
    pub parent: Option<String>,
    pub is_csharp: bool,
    pub is_abstract: bool,
    pub members: Vec<Member>,
    /// `const Runner := preload("runner.gd")`: names for other scripts.
    pub files: Vec<(String, String)>,
    pub classes: Vec<Script>,
}

#[derive(Debug, Clone)]
pub struct Member {
    pub name: String,
    pub kind: MemberKind,
    pub is_static: bool,
}

/// Types are written as in GDScript. `None` when the script doesn't say.
#[derive(Debug, Clone)]
pub enum MemberKind {
    Variable(Option<String>),
    Constant(Option<String>),
    Function { parameters: Vec<Parameter>, gives: Option<String> },
    Signal(Vec<Parameter>),
    Enum(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct Parameter {
    pub name: String,
    pub ty: Option<String>,
    pub optional: bool,
}

pub fn read(text: &str) -> Script {
    let lines = logical_lines(text);
    let mut at = 0;
    read_class(&lines, &mut at, 0)
}

/// Lines with their indentation, without comments, joined where a bracket is open. Text in quotes is emptied: only the
/// path in `extends "res://..."` matters, and that one is kept.
fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut depth = 0;
    let mut long_text: Option<&str> = None;
    for line in text.lines() {
        let mut rest = line;
        if let Some(quotes) = long_text {
            let Some(end) = rest.find(quotes) else { continue };
            rest = &rest[end + 3..];
            long_text = None;
        }
        let indent = line.len() - line.trim_start().len();
        let keep_text = line.trim_start().starts_with("extends") || line.trim_start().starts_with("class_name");
        let keep_text = keep_text || line.contains("load(");
        let mut clean = String::new();
        let open_before = depth > 0;
        while let Some(c) = rest.chars().next() {
            if rest.starts_with("\"\"\"") || rest.starts_with("'''") {
                let quotes = &rest[..3];
                match rest[3..].find(quotes) {
                    Some(end) => rest = &rest[end + 6..],
                    None => {
                        long_text = Some(if c == '"' { "\"\"\"" } else { "'''" });
                        rest = "";
                    }
                }
                clean.push_str("\"\"");
                continue;
            }
            if c == '"' || c == '\'' {
                let mut escaped = false;
                let end = rest[1..].char_indices().find(|(_, x)| {
                    let ends = !escaped && *x == c;
                    escaped = !escaped && *x == '\\';
                    ends
                });
                let end = end.map_or(rest.len(), |(i, _)| i + 2);
                clean.push_str(if keep_text { &rest[..end] } else { "\"\"" });
                rest = &rest[end..];
                continue;
            }
            match c {
                '#' => break,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                _ => {}
            }
            clean.push(c);
            rest = &rest[c.len_utf8()..];
        }
        let continued = out.last().is_some_and(|(_, l)| l.ends_with('\\'));
        if (open_before || continued) && !out.is_empty() {
            let last = &mut out.last_mut().expect("checked above").1;
            if continued {
                last.pop();
            }
            last.push(' ');
            last.push_str(clean.trim());
        } else if !clean.trim().is_empty() {
            out.push((indent, clean.trim().to_string()));
        }
    }
    out
}

fn read_class(lines: &[(usize, String)], at: &mut usize, indent: usize) -> Script {
    let mut script = Script::default();
    let mut abstract_next = false;
    while let Some((depth, line)) = lines.get(*at) {
        if *depth < indent {
            break;
        }
        *at += 1;
        if *depth > indent {
            continue; // Inside a function.
        }
        let mut line = line.as_str();
        // `@export_range(0, 10) var x: int`
        while let Some(rest) = line.strip_prefix('@') {
            let name = &rest[..rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len())];
            abstract_next |= name == "abstract";
            let rest = &rest[name.len()..];
            line = if rest.starts_with('(') { after_brackets(rest) } else { rest }.trim_start();
        }
        if line.is_empty() {
            continue;
        }
        let (is_static, line) = line.strip_prefix("static ").map_or((false, line), |l| (true, l.trim_start()));
        let (word, rest) =
            line.split_once(|c: char| !(c.is_alphanumeric() || c == '_')).map_or((line, ""), |(w, _)| (w, line[w.len()..].trim_start()));
        let is_abstract = std::mem::take(&mut abstract_next);
        let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let after = rest[name.len()..].trim_start();
        let mut add = |kind| script.members.push(Member { name: name.clone(), kind, is_static });
        match word {
            "class_name" => {
                script.is_abstract |= is_abstract;
                script.name = Some(name);
                if let Some(parent) = after.strip_prefix("extends ") {
                    script.parent = Some(parent.trim().trim_matches('"').to_string());
                }
            }
            "extends" => script.parent = Some(rest.trim_matches('"').to_string()),
            "class" => {
                let inside = lines.get(*at).map_or(indent, |l| l.0);
                let mut class = if inside > indent { read_class(lines, at, inside) } else { Script::default() };
                class.name = Some(name);
                class.is_abstract = is_abstract;
                if let Some(parent) = after.strip_prefix("extends ") {
                    class.parent = Some(parent.trim_end_matches([':', ' ']).trim_matches('"').to_string());
                }
                script.classes.push(class);
            }
            "var" => add(MemberKind::Variable(written_type(after))),
            "const" => {
                add(MemberKind::Constant(written_type(after)));
                if let Some(path) = loaded_script(after) {
                    script.files.push((name, path));
                }
            }
            "signal" => add(MemberKind::Signal(parameters(after))),
            "func" => {
                let gives =
                    after_brackets(after).trim_start().strip_prefix("->").map(|t| t.split(':').next().unwrap_or("").trim().to_string());
                add(MemberKind::Function { parameters: parameters(after), gives });
            }
            "enum" => {
                let inside = after.trim_start_matches('{').split('}').next().unwrap_or("");
                let values: Vec<String> =
                    inside.split(',').map(|v| v.split('=').next().unwrap_or("").trim().to_string()).filter(|v| !v.is_empty()).collect();
                if name.is_empty() {
                    for value in values {
                        script.members.push(Member { name: value, kind: MemberKind::Constant(Some("int".into())), is_static: false });
                    }
                } else {
                    add(MemberKind::Enum(values));
                }
            }
            _ => {}
        }
    }
    script
}

/// `res://runner.gd` of `:= preload("res://runner.gd")`
fn loaded_script(text: &str) -> Option<String> {
    let value = text.split_once('=')?.1.trim();
    let inside = value.strip_prefix("preload(").or_else(|| value.strip_prefix("load("))?.strip_suffix(')')?.trim();
    let path = inside.trim_matches(['"', '\'']);
    [".gd", ".ember"].iter().any(|end| path.ends_with(end)).then(|| path.to_string())
}

fn after_brackets(text: &str) -> &str {
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth == 0 {
                    return &text[i + 1..];
                }
            }
            _ => {}
        }
    }
    ""
}

/// From `: Type = value` or `:= value`.
fn written_type(text: &str) -> Option<String> {
    let text = text.strip_prefix(':')?;
    if let Some(value) = text.strip_prefix('=') {
        return guess_type(value.trim());
    }
    let end = text.find(['=', ':']).unwrap_or(text.len());
    let ty = text[..end].trim();
    (!ty.is_empty()).then(|| ty.to_string())
}

/// For `:=`: only what can be seen without understanding the code.
fn guess_type(value: &str) -> Option<String> {
    let found = if value.starts_with('"') {
        "String"
    } else if value == "true" || value == "false" {
        "bool"
    } else if value.parse::<i64>().is_ok() {
        "int"
    } else if value.parse::<f64>().is_ok() {
        "float"
    } else if value.starts_with(['{', '[']) && after_brackets(value).trim().is_empty() {
        if value.starts_with('{') { "Dictionary" } else { "Array" }
    } else {
        let name = value.split(['(', '.']).next()?;
        let made = value[name.len()..].starts_with('(') || value[name.len()..].starts_with(".new(");
        let whole = after_brackets(&value[value.find('(')?..]).is_empty();
        let is_type = name.starts_with(|c: char| c.is_ascii_uppercase());
        return (made && whole && is_type).then(|| name.to_string());
    };
    Some(found.to_string())
}

fn parameters(text: &str) -> Vec<Parameter> {
    let Some(inside) = text[..text.len() - after_brackets(text).len()].strip_prefix('(') else { return Vec::new() };
    // While somebody types, the `)` can still be missing.
    let inside = inside.strip_suffix(')').unwrap_or(inside);
    let mut parts = vec![String::new()];
    let mut depth = 0;
    for c in inside.chars() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        parts.last_mut().expect("never empty").push(c);
    }
    let parts = parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty());
    parts
        .map(|part| {
            let name: String = part.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            let after = part[name.len()..].trim_start();
            Parameter { name, ty: written_type(after), optional: after.contains('=') }
        })
        .collect()
}

/// A C# class marked `[GlobalClass]`. Only its name and parent: Ember accepts any member of it.
pub fn read_csharp(path: &str, text: &str) -> Option<Script> {
    let name = path.rsplit('/').next()?.strip_suffix(".cs")?;
    let marked = text.find("[GlobalClass")?;
    let head = &text[marked..];
    let head = &head[head.find(&format!("class {name}"))? + "class ".len() + name.len()..];
    let parent = head.split('{').next()?.trim().strip_prefix(':')?.split(',').next()?.trim();
    Some(Script { name: Some(name.to_string()), parent: Some(parent.to_string()), is_csharp: true, ..Script::default() })
}
