//! Statements: everything inside a function.

use super::value::{is_game_word, makes_it_a_name};
use super::{Limits, Parser};
use crate::ast::*;
use crate::lexer::Kind;
use crate::source::Span;

const CHANGES: &[(&str, Option<Operator>)] = &[
    ("=", None),
    ("+=", Some(Operator::Add)),
    ("-=", Some(Operator::Subtract)),
    ("*=", Some(Operator::Multiply)),
    ("/=", Some(Operator::Divide)),
    ("%=", Some(Operator::Remainder)),
    ("&=", Some(Operator::BitAnd)),
    ("|=", Some(Operator::BitOr)),
    ("^=", Some(Operator::BitXor)),
    ("<<=", Some(Operator::ShiftLeft)),
    (">>=", Some(Operator::ShiftRight)),
];

impl Parser<'_> {
    pub(super) fn done(&self, start: Span, kind: StatementKind) -> Statement {
        Statement { kind, span: self.since(start) }
    }

    pub(super) fn block(&mut self) -> Block {
        let start = self.here();
        let mut statements = Vec::new();
        if self.expect("{") {
            while !self.is_sign("}") && !self.at_end() && !self.starts_member() {
                let at = self.at;
                statements.push(self.statement());
                if self.at == at {
                    self.error(self.here(), "this doesn't belong here");
                    self.next();
                }
            }
            self.expect("}");
        }
        Block { statements, span: self.since(start) }
    }

    /// Whether a new member of the class seems to start here, because the `}` above it is missing. Members of the main class
    /// sit against the left edge and code never does.
    fn starts_member(&self) -> bool {
        let token = self.token(0);
        let edge = token.first && (token.span.start == 0 || self.source.as_bytes()[token.span.start as usize - 1] == b'\n');
        let words =
            ["void", "private", "protected", "static", "override", "late", "readonly", "signal", "enum", "class", "interface", "abstract"];
        edge && (self.word_at(0).is_some_and(|w| words.contains(&w) || (w == "state" && self.sign_at(2, "{"))) || self.is_sign("["))
    }

    pub(super) fn statement(&mut self) -> Statement {
        self.nested(Self::any_statement)
    }

    fn any_statement(&mut self) -> Statement {
        let start = self.here();
        if self.is_sign("{") {
            let block = self.block();
            return self.done(start, StatementKind::Block(block));
        }
        if self.eat(";") {
            self.error(start, "this ; does nothing");
            return self.done(start, StatementKind::Missing);
        }
        match self.word_at(0).unwrap_or_default() {
            "if" => self.if_statement(),
            "while" => {
                self.next();
                let condition = self.condition();
                let body = Box::new(self.body_after(self.before()));
                self.done(start, StatementKind::While { condition, body })
            }
            "for" => self.for_statement(),
            "switch" => {
                let statement = self.switch_statement();
                self.eat(";");
                statement
            }
            "after" | "every" if self.is_game_word() => self.timed(),
            _ => {
                let statement = self.one_line();
                self.expect(";");
                Statement { span: self.since(start), ..statement }
            }
        }
    }

    fn is_game_word(&self) -> bool {
        self.word_at(0).is_some_and(is_game_word) && !makes_it_a_name(&self.token(1).kind)
    }

    pub(super) fn timed(&mut self) -> Statement {
        let start = self.here();
        let word = self.word_at(0).unwrap_or_default().to_string();
        self.next();
        let time = self.time(&word);
        let body = Box::new(self.body_after(time.span));
        let kind = if word == "after" { StatementKind::After { time, body } } else { StatementKind::Every { time, body } };
        self.done(start, kind)
    }

    fn condition(&mut self) -> Value {
        self.expect("(");
        let value = self.with_limits(Limits::default(), Self::value);
        if self.is_sign("=") {
            self.error(self.here(), "to compare, write ==");
            self.next();
            self.with_limits(Limits::default(), Self::value);
        }
        self.expect(")");
        value
    }

    /// The body of an `if` or a loop: without braces it has to start on the same line.
    fn body_after(&mut self, before: Span) -> Statement {
        if self.token(0).first && !self.is_sign("{") {
            let span = if self.at_end() || self.is_sign("}") { before } else { self.here() };
            self.error(span, "use { } or put it on the same line");
            if self.at_end() || self.is_sign("}") {
                return Statement { kind: StatementKind::Missing, span };
            }
        }
        self.statement()
    }

    fn if_statement(&mut self) -> Statement {
        let start = self.here();
        self.next();
        let condition = self.condition();
        let then = Box::new(self.body_after(self.before()));
        let otherwise = self.eat_word("else").then(|| Box::new(self.body_after(self.before())));
        self.done(start, StatementKind::If { condition, then, otherwise })
    }

    fn for_statement(&mut self) -> Statement {
        let start = self.here();
        self.next();
        self.expect("(");
        let mut variables = Vec::new();
        loop {
            let ty = self.ty();
            let name = self.name("this variable");
            variables.push(Parameter { id: self.id(), ty, name, default: None });
            if !self.eat(",") {
                break;
            }
        }
        if self.is_sign("=") {
            self.error(self.here(), "loops look like this: for (int i in 10)");
            while !self.is_sign(")") && !self.at_end() && !self.is_sign("{") {
                self.next();
            }
            self.eat(")");
            let list = Value { id: self.id(), kind: ValueKind::Missing, span: start };
            let body = Box::new(self.body_after(self.before()));
            return self.done(start, StatementKind::For { variables, list, body });
        }
        self.expect_word("in");
        let list = self.with_limits(Limits::default(), Self::value);
        self.expect(")");
        let body = Box::new(self.body_after(self.before()));
        self.done(start, StatementKind::For { variables, list, body })
    }

    fn switch_statement(&mut self) -> Statement {
        let start = self.here();
        self.next();
        let value = self.condition();
        let mut arms = Vec::new();
        self.expect("{");
        while !self.is_sign("}") && !self.at_end() {
            let at = self.at;
            if self.eat_word("case") {
                self.error(self.before(), "leave out case, and write => instead of :");
            }
            let patterns = self.patterns();
            arms.push(Arm { patterns, body: self.statement() });
            if self.at == at {
                self.next();
            }
        }
        self.expect("}");
        self.done(start, StatementKind::Switch { value, arms })
    }

    /// One action without a block and without its `;`, as after `=>`.
    pub(super) fn one_line(&mut self) -> Statement {
        let start = self.here();
        if self.is_game_word()
            && let Some(statement) = self.game_statement()
        {
            return statement;
        }
        match self.word_at(0).unwrap_or_default() {
            "return" => {
                self.next();
                let ends = self.is_sign(";") || self.is_sign("}") || self.is_sign(")") || self.token(0).first;
                if ends {
                    return self.done(start, StatementKind::Return(None));
                }
                // No new variable here: `return shout ? a : b` looks like one of type `shout?`. And a `switch` gives a value.
                let is_action = self.is_game_word() || matches!(self.word_at(0), Some("return" | "break" | "continue"));
                let after = if is_action { self.one_line() } else { self.change() };
                let kind = match after.kind {
                    StatementKind::Value(value) => StatementKind::Return(Some(value)),
                    _ => StatementKind::ReturnAfter(Box::new(after)),
                };
                self.done(start, kind)
            }
            "break" => {
                self.next();
                self.done(start, StatementKind::Break)
            }
            "continue" => {
                self.next();
                self.done(start, StatementKind::Continue)
            }
            "foreach" => {
                self.error(start, "write for");
                self.for_statement()
            }
            "signal" => {
                self.error(start, "signals stand in the class, not in a function");
                while !self.is_sign(";") && !self.is_sign("}") && !self.at_end() {
                    self.next();
                }
                self.done(start, StatementKind::Missing)
            }
            "do" => {
                self.error(start, "use while");
                self.next();
                self.statement()
            }
            "if" | "while" | "for" => self.statement(),
            // Never a value here: a value can't stand alone.
            "switch" => self.switch_statement(),
            _ => self.variable().unwrap_or_else(|| self.change()),
        }
    }

    fn game_statement(&mut self) -> Option<Statement> {
        let start = self.here();
        let kind = match self.word_at(0)? {
            "go" => {
                self.next();
                StatementKind::Go(self.name("go"))
            }
            "after" | "every" => return Some(self.timed_line()),
            "tween" => {
                self.next();
                StatementKind::Tween(Box::new(self.tween()))
            }
            "cooldown" => {
                self.next();
                let time = self.time("cooldown");
                let otherwise = self.eat_word("else").then(|| Box::new(self.leave()));
                StatementKind::Cooldown { time, otherwise }
            }
            "check" => {
                self.next();
                StatementKind::Check(self.value())
            }
            _ => return None,
        };
        Some(self.done(start, kind))
    }

    /// `() => after 1s hide()`: the `;` belongs to what is around it.
    fn timed_line(&mut self) -> Statement {
        let start = self.here();
        let after = self.is_word("after");
        self.next();
        let time = self.time(if after { "after" } else { "every" });
        let body = if self.is_sign("{") { self.statement() } else { self.one_line() };
        let body = Box::new(body);
        self.done(start, if after { StatementKind::After { time, body } } else { StatementKind::Every { time, body } })
    }

    /// What comes after `else` when it has to leave.
    fn leave(&mut self) -> Statement {
        let start = self.here();
        let leaves = matches!(self.word_at(0), Some("return" | "break" | "continue" | "go"));
        if !leaves {
            self.error(start, "after else comes return, break, continue or go");
        }
        self.one_line()
    }

    /// A variable, when a type is directly followed by a name.
    fn variable(&mut self) -> Option<Statement> {
        let start = self.here();
        let is_const = self.eat_word("const");
        let (ty, name) = if self.eat_word("var") {
            (None, self.name("this variable"))
        } else {
            let found = self.attempt(|p| {
                let ty = p.try_full_type()?;
                // On a new line it is the next statement, unless it can only be a variable.
                let follows = p.name_at(0) && (!p.token(0).first || matches!(p.token(1).kind, Kind::Sign("=" | ";")));
                let follows = follows && !(matches!(ty.kind, TypeKind::Nullable(_)) && p.is_choice());
                follows.then(|| (Some(ty), p.name("this variable")))
            });
            match found {
                Some(found) => found,
                None if is_const => (Some(self.ty()), self.name("this variable")),
                None => return None,
            }
        };
        let id = self.id();
        let value = self.eat("=").then(|| self.value());
        let stays = self.stays();
        let otherwise = self.eat_word("else").then(|| Box::new(self.leave()));
        let variable = Variable { id, is_const, ty, name, value, stays, otherwise };
        Some(self.done(start, StatementKind::Variable(Box::new(variable))))
    }

    /// `is_dead ? one : two` starts like a variable `one` of the type `is_dead?`. Asked at the `one`.
    fn is_choice(&self) -> bool {
        let next = self.token(1);
        match &next.kind {
            Kind::Sign(":") => true,
            _ if next.first => false,
            Kind::Sign(sign) => !matches!(*sign, "=" | ";" | "}" | ")"),
            Kind::Word(word) => !matches!(word.as_str(), "stays" | "else"),
            _ => false,
        }
    }

    pub(super) fn stays(&mut self) -> Option<Box<Stays>> {
        self.eat_word("stays").then(|| {
            let low = self.bits(0);
            self.expect_word("to");
            Box::new(Stays { low, high: self.bits(0) })
        })
    }

    fn change(&mut self) -> Statement {
        let start = self.here();
        let target = self.value();
        if let Some((_, operator)) = CHANGES.iter().find(|(sign, _)| self.is_sign(sign)) {
            self.next();
            let value = self.value();
            // `player = find(Player) else return;`
            if self.is_word("else") && matches!(self.word_at(1), Some("return" | "break" | "continue" | "go")) {
                self.error(self.here(), "else only goes with a new variable: make one here, then give it on");
                self.next();
                self.leave();
            }
            return self.done(start, StatementKind::Assign { target, operator: *operator, value });
        }
        for (sign, up) in [("++", true), ("--", false)] {
            if self.eat(sign) {
                return self.done(start, StatementKind::Step { target, up });
            }
        }
        let kind = if matches!(target.kind, ValueKind::Missing) { StatementKind::Missing } else { StatementKind::Value(target) };
        self.done(start, kind)
    }
}
