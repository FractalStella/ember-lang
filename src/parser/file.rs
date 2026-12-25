//! Files, classes and their members.

use super::Parser;
use crate::ast::*;
use crate::lexer::Kind;
use crate::source::Span;

#[derive(Clone, Copy, PartialEq)]
enum Inside {
    Class,
    State,
    Interface,
}

impl Parser<'_> {
    pub(super) fn file(&mut self) -> File {
        let mut file = File::default();
        while self.is_word("using") {
            let using = self.using();
            file.usings.push(using);
        }
        if self.eat_word("namespace") {
            file.namespace = Some(self.path());
            if self.eat(";") {
                self.error(self.before(), "the namespace line has no ;");
            }
        }
        let mut private = false;
        while !self.at_end() {
            let at = self.at;
            let doc = self.doc(self.here().start);
            let tags = self.tags();
            private |= self.eat_word("private");
            if self.is_word("enum") {
                let mut small = self.enumeration();
                small.is_private = std::mem::take(&mut private);
                file.small.push(Small::Enum(small));
            } else if self.is_class_head() {
                self.class(&mut file, doc, tags, std::mem::take(&mut private));
            } else {
                let message =
                    if self.is_word("using") { "using lines go at the top" } else { "a file starts with its class: class Player : Node3D" };
                self.error(self.here(), message);
                while !self.at_end() && !self.is_class_head() {
                    self.next();
                }
            }
            if self.at == at {
                self.next();
            }
        }
        file
    }

    fn is_class_head(&self) -> bool {
        let at = usize::from(self.is_word("abstract"));
        matches!(self.word_at(at), Some("class" | "interface"))
    }

    fn path(&mut self) -> Name {
        let mut path = self.name("this line");
        while self.eat(".") {
            let part = self.name("this line");
            path = Name { text: path.text + "." + &part.text, span: path.span.to(part.span) };
        }
        path
    }

    fn using(&mut self) -> Using {
        let start = self.here();
        self.next();
        let name = self.path();
        let mut file = None;
        if self.eat("=") {
            let span = self.here();
            if let Kind::Text(text) = self.token(0).kind.clone() {
                self.next();
                file = Some(Name { text, span });
            } else {
                self.error(span, "write the path of a script, like \"res://Tank.gd\"");
            }
        }
        self.expect(";");
        Using { name, file, span: self.since(start) }
    }

    fn class(&mut self, file: &mut File, doc: String, tags: Vec<Tag>, is_private: bool) {
        let start = self.here();
        let is_abstract = self.eat_word("abstract");
        let is_interface = self.is_word("interface");
        self.next();
        let name = self.name(if is_interface { "an interface" } else { "a class" });
        let mut bases = Vec::new();
        if self.eat(":") {
            loop {
                bases.push(self.ty());
                if !self.eat(",") {
                    break;
                }
            }
        }
        let mut class = Class { name, is_interface, is_abstract, is_private, tags, bases, members: Vec::new(), doc, span: start };
        let inside = if is_interface { Inside::Interface } else { Inside::Class };
        if self.eat("{") {
            class.members = self.members(inside, true);
            self.expect("}");
            class.span = self.since(start);
            file.small.push(Small::Class(class));
            return;
        }
        if self.eat(";") {
            self.error(self.before(), "the class line has no ;");
        }
        class.members = self.members(inside, false);
        class.span = self.since(start);
        if file.main.is_some() || !file.small.is_empty() {
            self.error(class.name.span, "only the first class can go without { }");
            file.small.push(Small::Class(class));
        } else {
            file.main = Some(class);
        }
    }

    /// Members up to a `}`, or up to the first class with braces when the file itself is the class.
    fn members(&mut self, inside: Inside, braces: bool) -> Vec<Member> {
        let mut out = Vec::new();
        while !self.at_end() && !(braces && self.is_sign("}")) {
            let at = self.at;
            if !braces && self.starts_small_type() {
                break;
            }
            if self.is_sign("}") {
                self.error(self.here(), "there is one } too many");
                self.next();
                continue;
            }
            match self.member(inside) {
                Some(member) => out.push(member),
                None => self.skip_to_member(at),
            }
        }
        out
    }

    /// Whether a class with braces starts here, past its tags and `private`.
    fn starts_small_type(&mut self) -> bool {
        let (at, problems) = (self.at, self.problems.len());
        self.tags();
        self.eat_word("private");
        let found = self.is_class_head();
        self.at = at;
        self.problems.truncate(problems);
        found
    }

    fn skip_to_member(&mut self, at: usize) {
        if self.at == at {
            self.next();
        }
        while !self.at_end() && !self.is_sign("}") && !self.is_sign("{") && !self.token(0).first {
            self.next();
        }
        if self.is_sign("{") {
            self.block();
        }
    }

    fn tags(&mut self) -> Vec<Tag> {
        let mut out = Vec::new();
        while self.eat("[") {
            let name = self.name("a tag");
            let arguments = if self.is_sign("(") { self.arguments() } else { Vec::new() };
            self.expect("]");
            out.push(Tag { name, arguments });
        }
        out
    }

    fn modifiers(&mut self) -> Modifiers {
        let mut m = Modifiers::default();
        loop {
            match self.word_at(0).unwrap_or_default() {
                "private" | "protected" if m.access != Access::Public => self.error(self.here(), "private or protected, not both"),
                "private" => m.access = Access::Private,
                "protected" => m.access = Access::Protected,
                "static" => m.is_static = true,
                "const" => m.is_const = true,
                "readonly" => m.is_readonly = true,
                "late" => m.is_late = true,
                "override" => m.is_override = true,
                "abstract" => m.is_abstract = true,
                "public" => self.error(self.here(), "everything is public already: leave it out"),
                "virtual" => self.error(self.here(), "every function can be overridden already: leave virtual out"),
                "async" => self.error(self.here(), "every function can use await already: leave async out"),
                _ => return m,
            }
            self.next();
        }
    }

    /// The `///` lines right above a position.
    fn doc(&self, position: u32) -> String {
        let mut from = self.source[..position as usize].rfind('\n').map_or(0, |i| i + 1);
        let mut lines = Vec::new();
        while from > 0 {
            let start = self.source[..from - 1].rfind('\n').map_or(0, |i| i + 1);
            let Some(text) = self.source[start..from - 1].trim().strip_prefix("///") else { break };
            lines.push(text.trim().to_string());
            from = start;
        }
        lines.reverse();
        lines.join("\n")
    }

    fn member(&mut self, inside: Inside) -> Option<Member> {
        let start = self.here();
        let doc = self.doc(start.start);
        let tags = self.tags();
        let modifiers = self.modifiers();
        let mut kind = self.member_kind(inside, modifiers.is_abstract)?;
        if let MemberKind::State(state) = &mut kind {
            state.is_override = modifiers.is_override;
        }
        Some(Member { modifiers, tags, kind, doc, span: self.since(start) })
    }

    fn member_kind(&mut self, inside: Inside, is_abstract: bool) -> Option<MemberKind> {
        let word = self.word_at(0).unwrap_or_default().to_string();
        // `state Idle {`, but `state = 1` or `Tween tween` are ordinary names.
        let next_starts = |p: &Self| !matches!(p.token(1).kind, Kind::Sign("=" | ";" | "(" | "["));
        match word.as_str() {
            "signal" => {
                self.next();
                let name = self.name("a signal");
                let parameters = if self.is_sign("(") { self.parameters() } else { Vec::new() };
                self.expect(";");
                return Some(MemberKind::Signal { name, parameters });
            }
            "enum" => return Some(MemberKind::Enum(self.enumeration())),
            "state" if self.name_at(1) && self.sign_at(2, "{") => return Some(MemberKind::State(self.state(inside))),
            "when" if next_starts(self) || self.sign_at(1, "%") => return Some(MemberKind::When(self.when())),
            "after" | "every" if !matches!(self.token(1).kind, Kind::Sign("=" | ";")) && !self.name_then_end() => {
                return Some(MemberKind::Timed(self.timed()));
            }
            "class" | "interface" => {
                self.error(self.here(), "other classes go at the end of the file");
                return None;
            }
            _ => {}
        }
        if self.name_at(0) && self.sign_at(1, "(") {
            return self.constructor(inside);
        }
        let ty = if self.eat_word("void") {
            None
        } else {
            let found = self.try_full_type();
            if found.is_none() {
                let message = match word.as_str() {
                    "var" => "a field needs its type written",
                    "func" | "def" | "function" => "a function starts with its type: void jump()",
                    "" => "this doesn't belong here",
                    _ => "code goes inside a function",
                };
                self.error(self.here(), message);
                return None;
            }
            found
        };
        if !self.name_at(0) && !self.word_at(0).is_some_and(|_| !self.token(0).first) {
            self.error(self.before(), "this doesn't belong here");
            return None;
        }
        let name = self.name("this");
        if self.is_sign("(") {
            return Some(MemberKind::Function(self.function(ty, name, inside, is_abstract)));
        }
        let Some(ty) = ty else {
            self.error(name.span, "void is only for functions");
            return None;
        };
        self.field(ty, name)
    }

    /// `after x;`: a field whose type is called `after`.
    fn name_then_end(&self) -> bool {
        self.name_at(1) && matches!(self.token(2).kind, Kind::Sign("=" | ";" | "{"))
    }

    fn constructor(&mut self, inside: Inside) -> Option<MemberKind> {
        let name = self.name("this");
        let parameters = self.parameters();
        if inside != Inside::Class || self.is_sign(";") {
            self.error(
                name.span,
                if inside == Inside::Class { "code goes inside a function" } else { "a function starts with its type: void jump()" },
            );
            self.eat(";");
            return None;
        }
        let mut base = None;
        if self.eat(":") {
            self.expect_word("base");
            base = Some(self.arguments());
        }
        let body = Some(self.body(false));
        Some(MemberKind::Constructor { function: Function { ty: None, name, parameters, body }, base })
    }

    fn parameters(&mut self) -> Vec<Parameter> {
        self.expect("(");
        self.list(")", |p| {
            let ty = p.ty();
            let name = p.name("this parameter");
            let id = p.id();
            let default = p.eat("=").then(|| p.value());
            Parameter { id, ty, name, default }
        })
    }

    fn function(&mut self, ty: Option<TypeRef>, name: Name, inside: Inside, is_abstract: bool) -> Function {
        let parameters = self.parameters();
        let body = if self.eat(";") {
            if inside != Inside::Interface && !is_abstract {
                self.error(name.span, format!("{} needs a body: {{ }}", name.text));
            }
            None
        } else {
            if inside == Inside::Interface {
                self.error(self.here(), "an interface only lists functions: end this one with ;");
            }
            Some(self.body(ty.is_some()))
        };
        Function { ty, name, parameters, body }
    }

    /// `gives` when it has to give a value: a `switch` there is one.
    pub(super) fn body(&mut self, gives: bool) -> Body {
        if self.eat("=>") {
            let start = self.here();
            let line = if gives && self.is_word("switch") {
                let value = self.value();
                self.done(start, StatementKind::Value(value))
            } else {
                self.one_line()
            };
            // A `switch` or `if` ends by itself.
            if !matches!(self.before().text(self.source), "}" | ";") || self.is_sign(";") {
                self.expect(";");
            }
            return Body::Line(Box::new(line));
        }
        Body::Block(self.block())
    }

    fn field(&mut self, ty: TypeRef, name: Name) -> Option<MemberKind> {
        let id = self.id();
        let value = self.eat("=").then(|| self.value());
        let stays = self.stays();
        let mut field = Field { id, ty, name, value, stays, get: None, set: None };
        if !self.eat("{") {
            self.expect(";");
            return Some(MemberKind::Field(field));
        }
        while !self.is_sign("}") && !self.at_end() {
            if self.eat_word("get") {
                field.get = Some(self.body(true));
            } else if self.eat_word("set") {
                let id = self.id();
                field.set = Some(Setter { id, body: self.body(false) });
            } else {
                self.error(self.here(), "only get and set go in here");
                self.next();
            }
        }
        self.expect("}");
        Some(MemberKind::Field(field))
    }

    fn enumeration(&mut self) -> Enum {
        self.next();
        let name = self.name("an enum");
        self.expect("{");
        let values = self.list("}", |p| {
            let name = p.name("this value");
            let value = p.eat("=").then(|| p.value());
            (name, value)
        });
        self.eat(";");
        Enum { name, values, is_private: false }
    }

    fn state(&mut self, inside: Inside) -> State {
        let start: Span = self.here();
        self.next();
        let name = self.name("a state");
        if inside != Inside::Class {
            self.error(name.span, "a state can't be inside another one");
        }
        self.expect("{");
        let members = self.members(Inside::State, true);
        self.expect("}");
        State { name, is_override: false, members, span: self.since(start) }
    }

    fn when(&mut self) -> When {
        self.next();
        let source = self.when_source();
        let mut names = Vec::new();
        if self.eat("(") {
            names = self.list(")", |p| (p.id(), p.name("this")));
        }
        When { source, names, body: self.body(false) }
    }

    /// `$Door.opened`: read without the brackets, which hold names and not values.
    fn when_source(&mut self) -> Value {
        let start = self.here();
        let kind = match self.token(0).kind.clone() {
            Kind::NodePath(path) => ValueKind::Node { path, unique: false },
            Kind::Sign("%") if self.word_at(1).is_some() || matches!(self.token(1).kind, Kind::Quoted(_)) => {
                self.next();
                let (Kind::Word(path) | Kind::Quoted(path)) = self.token(0).kind.clone() else { unreachable!("checked above") };
                ValueKind::Node { path, unique: true }
            }
            Kind::Word(word) if word == "this" => ValueKind::This,
            Kind::Word(word) if self.name_at(0) => ValueKind::Name(word),
            _ => {
                self.error(start, "when needs a signal, like $Button.pressed");
                return Value { id: self.id(), kind: ValueKind::Missing, span: start };
            }
        };
        self.next();
        let mut value = Value { id: self.id(), kind, span: self.since(start) };
        while self.is_sign(".") || self.is_sign("?.") {
            let safe = self.is_sign("?.");
            self.next();
            let name = self.member_name();
            value = Value { id: self.id(), kind: ValueKind::Member { target: Box::new(value), name, safe }, span: self.since(start) };
        }
        value
    }
}
