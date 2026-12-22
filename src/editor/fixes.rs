//! Quick fixes: changes to the code that solve a problem. Each problem says in its message what is wrong, and often what to
//! write instead, so the fix is found by that message. The tests keep the two together.

use super::hover::{gives_name, written_name};
use super::names::written_parameters;
use super::{Edit, View, each_part, each_value};
use crate::ast::*;
use crate::check::world::{Language, MemberKind as Found};
use crate::source::{Problem, Span, closest};
use crate::types::{ClassId, Type};
use crate::walk::Part;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    pub title: String,
    /// What changes in each file.
    pub edits: BTreeMap<String, Vec<Edit>>,
}

fn insert(at: u32, text: impl Into<String>) -> Edit {
    Edit { span: Span { start: at, end: at }, text: text.into() }
}

fn replace(span: Span, text: impl Into<String>) -> Edit {
    Edit { span, text: text.into() }
}

/// The part of a message between two others.
fn between<'m>(message: &'m str, before: &str, after: &str) -> Option<&'m str> {
    let from = if before.is_empty() { 0 } else { message.find(before)? + before.len() };
    let rest = &message[from..];
    if after.is_empty() { Some(rest) } else { rest.find(after).map(|to| &rest[..to]) }
}

impl View<'_, '_> {
    /// The fixes for the problems that touch a part of a file, with the problem each one solves.
    pub fn fixes(&self, path: &str, part: Span) -> Vec<(Problem, Fix)> {
        let Some(file) = self.file(path) else { return Vec::new() };
        let touches = |span: Span| span.start <= part.end && part.start <= span.end;
        let problems = self.checked.problems.files[file].iter().filter(|p| touches(p.span));
        let mut out: Vec<(Problem, Fix)> = Vec::new();
        for problem in problems {
            for fix in self.fixes_for(file, problem) {
                if !out.iter().any(|(_, f)| *f == fix) {
                    out.push((problem.clone(), fix));
                }
            }
        }
        out
    }

    fn fix(&self, file: usize, title: impl Into<String>, edits: Vec<Edit>) -> Fix {
        Fix { title: title.into(), edits: BTreeMap::from([(self.source(file).path.clone(), edits)]) }
    }

    fn fixes_for(&self, file: usize, problem: &Problem) -> Vec<Fix> {
        let (message, span) = (problem.message.as_str(), problem.span);
        let text = &self.source(file).text;
        let code = span.text(text);
        let one = |title: String, edit: Edit| vec![self.fix(file, title, vec![edit])];
        if let Some(name) = between(message, "did you mean ", "?") {
            return one(format!("Change to {name}"), replace(self.named_part(file, span), name));
        }
        if let Some(namespace) = between(message, ": add using ", ";") {
            return one(format!("Add using {namespace};"), self.add_using(file, namespace));
        }
        if let Some(name) = between(message, "is close to ", ", and Godot won't call it") {
            return one(format!("Change to {name}"), replace(span, name));
        }
        if let Some(name) = between(message, "", " has no underscore in Ember") {
            return one(format!("Change to {name}"), replace(span, name));
        }
        if message.contains("can be null") || message.contains("may be gone by now") {
            return self.null_fixes(file, span);
        }
        if message.contains("could be anything") {
            return self.convert_fix(file, span).into_iter().collect();
        }
        if message.contains("switch doesn't cover ") {
            return self.arms_fix(file, span).into_iter().collect();
        }
        if message.contains(" must have ") {
            return self.promised_fix(file, span).into_iter().collect();
        }
        if message.contains(": write override") {
            return self.before_member(file, span, "override ").map(|e| self.fix(file, "Add override", vec![e])).into_iter().collect();
        }
        if message.contains(": add [OnReady]") {
            return self.before_field(file, span).map(|e| self.fix(file, "Add [OnReady]", vec![e])).into_iter().collect();
        }
        if message.contains(": call base.ready()") {
            return self.base_ready_fix(file, span).into_iter().collect();
        }
        if message.contains(" has no function \"") || message.starts_with("there is no \"") || message.contains(" has no field \"") {
            return self.unknown_name_fixes(file, span);
        }
        if let Some(ty) = between(message, "has no value: give it one, or use late or ", "?") {
            return self.empty_field_fixes(file, span, ty);
        }
        if let Some(sign) = between(message, "", " is missing here").filter(|s| s.len() <= 2 && *s != "$") {
            return one(format!("Add {sign}"), insert(span.end, sign));
        }
        self.habit_fix(file, problem).or_else(|| self.plain_fix(file, message, span, code)).into_iter().collect()
    }

    /// The last name in a span: `Fod` of `Kind.Fod`.
    fn named_part(&self, file: usize, span: Span) -> Span {
        let code = span.text(&self.source(file).text);
        let from = code.rfind('.').filter(|_| code.chars().all(|c| c == '.' || crate::lexer::is_name_part(c))).map_or(0, |i| i + 1);
        Span { start: span.start + from as u32, end: span.end }
    }

    /// What people write out of habit from GDScript and C#.
    fn habit_fix(&self, file: usize, problem: &Problem) -> Option<Fix> {
        let (message, span) = (problem.message.as_str(), problem.span);
        let source = self.source(file);
        let code = span.text(&source.text);
        let one = |title: String, edit: Edit| Some(self.fix(file, title, vec![edit]));
        if let Some(word) = message.strip_prefix("use ").filter(|w| matches!(*w, "this" | "base" | "check" | "await")) {
            // `assert(x)` keeps its brackets: `check (x)`
            let word = if word == "check" { "check " } else { word };
            return one(format!("Change to {}", word.trim()), replace(span, word));
        }
        if message == "write for" {
            let word = Span { end: span.start + "foreach".len() as u32, ..span };
            return one("Change to for".into(), replace(word, "for"));
        }
        if message.ends_with(" needs no new") {
            let name = code.strip_prefix("new")?.trim_start();
            let word = Span { end: span.end - name.len() as u32, ..span };
            return one("Remove new".into(), replace(word, ""));
        }
        if message == "leave out case, and write => instead of :" {
            let line = &source.text[span.start as usize..];
            let colon = line[..line.find('\n').unwrap_or(line.len())].find(':')? as u32 + span.start;
            let case = Span { end: span.start + "case ".len() as u32, ..span };
            let edits = vec![replace(case, ""), replace(Span { start: colon, end: colon + 1 }, " =>")];
            return Some(self.fix(file, "Write it with =>", edits));
        }
        if message == "everything is public already: leave it out" {
            return one("Remove public".into(), replace(Span { end: span.end + 1, ..span }, ""));
        }
        if message == "text goes between \" and \"" {
            let quoted = code.trim_matches('\'').replace('"', "\\\"");
            return one("Use \" \"".into(), replace(span, format!("\"{quoted}\"")));
        }
        if message == "a comment starts with //" {
            return one("Change to //".into(), replace(Span { end: span.start + 1, ..span }, "//"));
        }
        if let Some(number) = between(message, "write ", " without ").filter(|n| n.starts_with(|c: char| c.is_ascii_digit())) {
            return one(format!("Change to {number}"), replace(span, number));
        }
        if message.contains("write $\"") && !code.contains('"') {
            return one("Put it in a text".into(), replace(span, format!("$\"{{{code}}}\"")));
        }
        if message.ends_with(" has no ;") {
            return one("Remove the ;".into(), replace(span, ""));
        }
        None
    }

    /// Fixes that the message spells out.
    fn plain_fix(&self, file: usize, message: &str, span: Span, code: &str) -> Option<Fix> {
        let source = self.source(file);
        let one = |title: String, edit: Edit| Some(self.fix(file, title, vec![edit]));
        if message == "use { } or put it on the same line" {
            return self.braces_fix(file, span);
        }
        if message.ends_with(": write await") {
            return one("Add await".into(), insert(span.start, "await "));
        }
        if message.starts_with("write the type: ") {
            let ty = between(message, "write the type: ", "").and_then(|t| t.rsplit_once(' ')).map(|(ty, _)| ty)?;
            let before = &source.text[..span.start as usize];
            let var = before.rfind("var")? as u32;
            return one(format!("Write the type: {ty}"), replace(Span { start: var, end: var + 3 }, ty));
        }
        if message.starts_with("nothing here uses ") {
            let after = source.text[span.end as usize..].starts_with('\n');
            return one("Remove this line".into(), replace(Span { end: span.end + u32::from(after), ..span }, ""));
        }
        if message.ends_with(" isn't called: add ( )") {
            return one("Add ()".into(), insert(span.end, "()"));
        }
        if message.ends_with(" needs a body: { }") {
            let rest = &source.text[span.end as usize..];
            let end = span.end + rest.find(';')? as u32;
            return one("Add a body".into(), replace(Span { start: end, end: end + 1 }, " { }"));
        }
        if message.starts_with("write new ") {
            return one("Add new".into(), insert(span.start, "new "));
        }
        if let Some(signal) = between(message, "write ", ".emit(...)") {
            return one("Add .emit".into(), insert(span.start + signal.len() as u32, ".emit"));
        }
        let right = message.strip_prefix("write ")?;
        let is_code = right != "it" && right.chars().all(|c| crate::lexer::is_name_part(c) || ".[]".contains(c));
        (is_code && right != code).then(|| self.fix(file, format!("Change to {right}"), vec![replace(span, right)]))
    }

    // Null

    fn null_fixes(&self, file: usize, span: Span) -> Vec<Fix> {
        let source = self.source(file);
        let text = &source.text;
        let code = span.text(text);
        let mut out = Vec::new();
        let is_name = !code.is_empty() && code.chars().all(|c| crate::lexer::is_name_part(c) || c == '.');
        let statement = self.statement_around(file, span);
        let variable = statement.and_then(|s| if let StatementKind::Variable(v) = &s.kind { Some(v) } else { None });
        if let (Some(statement), None, true) = (statement, variable, is_name) {
            let edits = self.only_when(file, statement.span, &format!("{code} != null"));
            out.extend(edits.map(|edits| self.fix(file, format!("Only when {code} isn't null"), edits)));
        }
        if text[span.end as usize..].starts_with('.') {
            out.push(self.fix(file, "Use ?.", vec![insert(span.end, "?")]));
        }
        if let Some(variable) = variable.filter(|v| v.otherwise.is_none() && v.value.as_ref().is_some_and(|x| x.span == span)) {
            let leaves = match self.gives_around(file, span) {
                Some(ty) => format!(" else return {}", self.starting_value(&ty)),
                None => " else return".into(),
            };
            out.push(self.fix(file, format!("Add{leaves}"), vec![insert(span.end, leaves)]));
            if let Some(ty) = &variable.ty {
                out.push(self.fix(file, format!("Make it {}?", ty.span.text(text)), vec![insert(ty.span.end, "?")]));
            }
        }
        out
    }

    /// Puts an `if` before a statement. `None` right behind a `=>`, where the line would need a whole new shape.
    fn only_when(&self, file: usize, statement: Span, condition: &str) -> Option<Vec<Edit>> {
        let text = &self.source(file).text;
        let before = self.token_before(file, statement.start)?;
        let condition = format!("if ({condition}) ");
        match before.text(text) {
            "=>" => None,
            "{" | "}" | ";" => Some(vec![insert(statement.start, condition)]),
            // The body of another `if`: without `{ }` its `else` would belong to the new one.
            _ => {
                let end = statement.end + u32::from(text[statement.end as usize..].starts_with(';'));
                Some(vec![insert(statement.start, format!("{{ {condition}")), insert(end, " }")])
            }
        }
    }

    /// The last word or sign before a place. Comments don't count.
    fn token_before(&self, file: usize, at: u32) -> Option<Span> {
        let tokens = crate::lexer::lex(&self.source(file).text).tokens;
        tokens.iter().rev().find(|t| t.span.end <= at && t.kind != crate::lexer::Kind::End).map(|t| t.span)
    }

    /// The innermost statement around a place.
    fn statement_around(&self, file: usize, span: Span) -> Option<&Statement> {
        let mut found: Option<&Statement> = None;
        each_part(self.source(file), &mut |part| {
            if let Part::Statement(s) = part
                && s.span.start <= span.start
                && span.end <= s.span.end
            {
                found = Some(s);
            }
        });
        found
    }

    /// What the function around a place gives, or `None` for `void`.
    fn gives_around(&self, file: usize, span: Span) -> Option<Type> {
        let (class, member) = self.member_around(file, span)?;
        let name = written_name(member)?;
        match &self.world().script(class)?.members.get(&name.text)?.kind {
            Found::Function(f) if f.gives != Type::Void => Some(f.gives.clone()),
            _ => None,
        }
    }

    /// `data` becomes `data as int ?? 0`.
    fn convert_fix(&self, file: usize, span: Span) -> Option<Fix> {
        let (mut wanted, mut is_whole) = (None, true);
        each_value(self.source(file), &mut |value| {
            if value.span == span {
                wanted = self.checked.notes[file].fits.get(&value.id).or(wanted);
                use ValueKind::*;
                is_whole &= !matches!(value.kind, Choice { .. } | Fallback { .. } | Binary { .. } | Prefix { .. } | In { .. } | Await(_));
            }
        });
        let ty = wanted?;
        let start = self.starting_value(ty);
        let is_plain = matches!(ty, Type::Bool | Type::Int | Type::Float | Type::Text);
        let added = if is_plain {
            format!(" as {} ?? {start}", self.world().type_name(ty))
        } else {
            format!(" as {}", self.world().type_name(&ty.solid()))
        };
        let title = format!("Add{added}");
        // `as` would only take the last part of `a ? b : c`.
        let edits =
            if is_whole { vec![insert(span.end, added)] } else { vec![insert(span.start, "("), insert(span.end, format!("){added}"))] };
        Some(self.fix(file, title, edits))
    }

    // Classes and their members

    /// The class and member around a place. A member of a state counts as the state's.
    fn member_around(&self, file: usize, span: Span) -> Option<(ClassId, &Member)> {
        let world = self.world();
        let classes = world.scripts().filter(|(_, c)| c.language == Language::Ember && c.file == file);
        classes.map(|(id, _)| id).find_map(|id| {
            let mut members = world.written_members(id, None);
            let mut found = None;
            while let Some(member) = members.iter().find(|m| m.span.start <= span.start && span.end <= m.span.end).copied() {
                found = Some(member);
                let MemberKind::State(state) = &member.kind else { break };
                if span == state.name.span {
                    break;
                }
                members = state.members.iter().collect();
            }
            found.map(|m| (id, m))
        })
    }

    /// Puts a word between the modifiers of a member and its type.
    fn before_member(&self, file: usize, span: Span, word: &str) -> Option<Edit> {
        let (_, member) = self.member_around(file, span)?;
        let source = self.source(file);
        let start = match &member.kind {
            MemberKind::Function(Function { ty: Some(ty), .. }) | MemberKind::Field(Field { ty, .. }) => ty.span.start,
            MemberKind::Function(Function { ty: None, name, .. }) => source.text[..name.span.start as usize].rfind("void")? as u32,
            MemberKind::State(state) => state.span.start,
            _ => return None,
        };
        Some(insert(start, word))
    }

    fn before_field(&self, file: usize, span: Span) -> Option<Edit> {
        let (_, member) = self.member_around(file, span)?;
        Some(insert(member.span.start, "[OnReady] "))
    }

    fn empty_field_fixes(&self, file: usize, span: Span, ty: &str) -> Vec<Fix> {
        let Some((_, Member { kind: MemberKind::Field(field), .. })) = self.member_around(file, span) else { return Vec::new() };
        let late = self.before_member(file, span, "late ").map(|e| self.fix(file, "Add late: code fills it later", vec![e]));
        let nullable = self.fix(file, format!("Make it {ty}?: it can be null"), vec![insert(field.ty.span.end, "?")]);
        late.into_iter().chain([nullable]).collect()
    }

    fn base_ready_fix(&self, file: usize, span: Span) -> Option<Fix> {
        let (_, Member { kind: MemberKind::Function(function), .. }) = self.member_around(file, span)? else { return None };
        let source = self.source(file);
        let indent = self.indent_at(file, span.start);
        let edits = match function.body.as_ref()? {
            Body::Block(block) => vec![insert(block.span.start + 1, format!("\n{indent}    base.ready();"))],
            Body::Line(line) => {
                let arrow = source.text[..line.span.start as usize].rfind("=>")? as u32;
                let end = line.span.end + u32::from(source.text[line.span.end as usize..].starts_with(';'));
                let code = line.span.text(&source.text);
                let body = format!("{{\n{indent}    base.ready();\n{indent}    {code};\n{indent}}}");
                vec![replace(Span { start: arrow, end }, body)]
            }
        };
        Some(self.fix(file, "Add base.ready()", edits))
    }

    fn arms_fix(&self, file: usize, span: Span) -> Option<Fix> {
        let source = self.source(file);
        let switch = self.switch_around(file, span.start)?;
        let missing = self.missing_arms(file, &switch);
        let indent = self.indent_at(file, switch.span.start);
        let inner = format!("{indent}    ");
        let close = source.text[..switch.span.end as usize].rfind('}')?;
        let before = source.text[..close].trim_end();
        let body = format!("\n{inner}{}\n{indent}", self.write_arms(&switch, &missing, &inner));
        let mut edits = vec![replace(Span::new(before.len(), close), body)];
        // The last arm of a `switch` that gives a value may have no comma yet.
        if let (Some((_, last)), true) = (switch.arms.last(), switch.gives.is_some())
            && self.token_before(file, close as u32).is_some_and(|t| t.text(&source.text) != ",")
        {
            edits.insert(0, insert(last.end, ","));
        }
        Some(self.fix(file, format!("Add {}", missing.join(", ")), edits))
    }

    /// The functions that an interface or abstract class asks for.
    fn promised_fix(&self, file: usize, span: Span) -> Option<Fix> {
        let world = self.world();
        let (class, _) = world.scripts().find(|(id, c)| c.file == file && world.written(*id).is_some_and(|w| w.name.span == span))?;
        let mut functions = Vec::new();
        for (member, needs_override) in self.to_override(class, None) {
            let Found::Function(function) = &member.kind else { continue };
            if function.is_abstract {
                let parameters = member.owner.and_then(|o| written_parameters(world, o, &member.name)).map(|_| &function.parameters);
                let shown = super::hover::parameter_list(world, parameters.unwrap_or(&function.parameters));
                let word = if needs_override { "override " } else { "" };
                let body = self.body_of(&function.gives);
                functions.push(format!("{word}{} {}({shown}) {body}", gives_name(world, &function.gives), member.name));
            }
        }
        let edit = self.add_members(class, &functions)?;
        let title = if functions.len() == 1 {
            "Add the missing function".to_string()
        } else {
            format!("Add the {} missing functions", functions.len())
        };
        Some(self.fix(file, title, vec![edit]))
    }

    /// Puts functions at the end of a class.
    fn add_members(&self, class: ClassId, functions: &[String]) -> Option<Edit> {
        let world = self.world();
        let script = world.script(class)?;
        let written = world.written(class)?;
        let source = self.source(script.file);
        let has_braces = script.small.is_some() && written.span.text(&source.text).ends_with('}');
        let indent = if has_braces { "    " } else { "" };
        let mut at = written.span.end as usize - usize::from(has_braces);
        let before = source.text[..at].trim_end();
        let gap = if before.ends_with('{') { "\n" } else { "\n\n" };
        at = before.len();
        let functions: Vec<String> =
            functions.iter().map(|f| f.lines().map(|l| format!("{indent}{l}")).collect::<Vec<_>>().join("\n")).collect();
        let end = if has_braces && !source.text[at..].starts_with('\n') { "\n" } else { "" };
        Some(insert(at as u32, format!("{gap}{}{end}", functions.join("\n\n"))))
    }

    // Names that nobody knows

    fn unknown_name_fixes(&self, file: usize, span: Span) -> Vec<Fix> {
        let world = self.world();
        let source = self.source(file);
        let name = span.text(&source.text);
        let notes = &self.checked.notes[file];
        let mut out = Vec::new();
        let (mut target, mut call) = (None, None);
        each_value(source, &mut |value| match &value.kind {
            ValueKind::Member { target: of, name, .. } if name.span == span => target = Some(of.as_ref()),
            ValueKind::New { fields, .. } if fields.iter().any(|(n, _)| n.span == span) => target = Some(value),
            ValueKind::Call { function, arguments } => {
                let called = match &function.kind {
                    ValueKind::Member { name, .. } => name.span,
                    _ => function.span,
                };
                if called == span {
                    call = Some((value, arguments));
                }
            }
            _ => {}
        });
        let around = self.member_around(file, span);
        let here = around.map(|(class, _)| class);
        let class = target.map_or(here, |t| match notes.ty(t.id) {
            Type::Name(inner) => inner.class(),
            ty => ty.class(),
        });
        let Some(class) = class else { return out };
        if target.is_some() {
            let known: Vec<String> = self.members_of_kind(class, call.is_some());
            if let Some(right) = closest(name, known.iter().map(|k| k.as_str())) {
                out.push(self.fix(file, format!("Change to {right}"), vec![replace(span, right)]));
            }
        }
        if let (Some((value, arguments)), Some(script)) = (call, world.script(class).filter(|c| c.language == Language::Ember)) {
            let is_statement =
                matches!(self.statement_around(file, span), Some(Statement { kind: StatementKind::Value(v), .. }) if v.id == value.id);
            let gives = notes.fits.get(&value.id).filter(|t| !is_statement && !t.is_unknown()).cloned().unwrap_or(Type::Void);
            // Called with the name of the class, or from a function that has no `this`.
            let by_name = target.is_some_and(|t| matches!(notes.ty(t.id), Type::Name(_)));
            let is_static = by_name || (target.is_none() && around.is_some_and(|(_, m)| m.modifiers.is_static));
            let word = if is_static { "static " } else { "" };
            let function =
                format!("{word}{} {name}({}) {}", gives_name(world, &gives), self.guess_parameters(file, arguments), self.body_of(&gives));
            if let Some(edit) = self.add_members(class, &[function]) {
                let place = if here == Some(class) { String::new() } else { format!(" in {}", script.name) };
                out.push(self.fix(script.file, format!("Create {name}(){place}"), vec![edit]));
            }
        }
        out
    }

    fn members_of_kind(&self, class: ClassId, functions: bool) -> Vec<String> {
        let world = self.world();
        let is_kind = |name: &String| world.member(class, name).is_some_and(|m| matches!(m.kind, Found::Function(_)) == functions);
        world.member_names(class).into_iter().filter(is_kind).collect()
    }

    fn guess_parameters(&self, file: usize, arguments: &[Argument]) -> String {
        let world = self.world();
        let source = self.source(file);
        let mut names: Vec<String> = Vec::new();
        let mut out = Vec::new();
        for argument in arguments {
            let ty = self.checked.notes[file].ty(argument.value.id).solid();
            let ty = if matches!(ty, Type::Unknown | Type::Null | Type::Void) { Type::Variant } else { ty };
            let written = argument.value.span.text(&source.text);
            let written = argument.name.as_ref().map_or(written, |n| n.text.as_str());
            let last = written.rsplit('.').next().unwrap_or("");
            let is_name = last.starts_with(|c: char| c.is_lowercase()) && last.chars().all(crate::lexer::is_name_part);
            let is_name = is_name && !crate::parser::RESERVED.contains(&last);
            let base = if is_name { last } else { "value" };
            let taken = names.iter().filter(|n| n.trim_end_matches(|c: char| c.is_ascii_digit()) == base).count();
            let name = if taken == 0 { base.to_string() } else { format!("{base}{}", taken + 1) };
            out.push(format!("{} {name}", world.type_name(&ty)));
            names.push(name);
        }
        out.join(", ")
    }

    /// A body on the next line gets its `{ }`.
    fn braces_fix(&self, file: usize, span: Span) -> Option<Fix> {
        let source = self.source(file);
        let mut body = None;
        each_part(source, &mut |part| {
            if let Part::Statement(s) = part
                && s.span.start == span.start
                && body.is_none()
            {
                body = Some(s.span);
            }
        });
        let body = body?;
        let head = self.token_before(file, body.start)?.end;
        let indent = self.indent_at(file, head);
        // Anything behind it on the line, like a comment, stays there.
        let line = source.text[body.end as usize..].find('\n').map_or(source.text.len(), |i| body.end as usize + i);
        Some(self.fix(file, "Add { }", vec![insert(head, " {"), insert(line as u32, format!("\n{indent}}}"))]))
    }

    // Asked for without a problem

    /// Removes the `using` lines that nothing needs.
    pub fn tidy_usings(&self, path: &str) -> Option<Fix> {
        let file = self.file(path)?;
        let unused = self.checked.problems.files[file].iter().filter(|p| p.message.starts_with("nothing here uses "));
        let edits: Vec<Edit> =
            unused.flat_map(|p| self.plain_fix(file, &p.message, p.span, "")).flat_map(|f| f.edits.into_values().flatten()).collect();
        (!edits.is_empty()).then(|| self.fix(file, "Remove using lines nobody needs", edits))
    }

    /// Writes `private` in front of a member.
    pub fn private_fix(&self, file: usize, span: Span) -> Option<Fix> {
        let (_, member) = self.member_around(file, span)?;
        Some(self.fix(file, "Make it private", vec![insert(member.span.start, "private ")]))
    }

    fn body_of(&self, gives: &Type) -> String {
        match gives {
            Type::Void => "{\n    \n}".into(),
            _ => format!("{{\n    return {};\n}}", self.starting_value(gives)),
        }
    }
}
