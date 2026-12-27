//! Mistakes that the engine doesn't find by itself. Wrong places in a list, destroyed objects and divisions by 0 aren't here:
//! engine/ember.patch looks for them while a script runs, also in an exported game, where Godot leaves its own checks out.

use super::{Code, Leave, Maker, gdc};
use crate::ast::Value;
use crate::check::notes::Use;
use crate::check::world::MemberKind;
use crate::types::Type;

impl Maker<'_, '_> {
    /// The statement that leaves the running function.
    pub(super) fn leaving(&mut self) -> String {
        match self.leave.clone() {
            Leave::Nothing => "return".into(),
            Leave::Every => "return false".into(),
            Leave::Value(ty) => {
                let start = self.start_value(&ty);
                let start = match &ty {
                    Type::List(item) => self.typed_list(&start, item),
                    Type::Dictionary(pair) => self.typed_dictionary(&start, pair),
                    Type::Function(_) => "Callable()".into(),
                    Type::Signal(_) => "Signal()".into(),
                    _ => start,
                };
                format!("return {start}")
            }
        }
    }

    fn stop_unless(&mut self, good: &str, message: &str) {
        self.push(format!("if not ({good}):"));
        let leaving = self.leaving();
        self.deeper(|m| {
            m.push_mistake(message);
            m.push(leaving);
        });
    }

    /// Says what went wrong. With the place: an exported game only knows that itself with a setting most games leave off.
    pub(super) fn push_mistake(&mut self, message: &str) {
        let runtime = self.runtime();
        let path = self.world.project.sources[self.file].path.trim_start_matches("res://");
        let message = gdc::quoted(&format!("{path}:{} {message}", self.line));
        self.push(format!("{runtime}.stopped({message})"));
    }

    /// Before using what is in a `late` field. The engine finds everything else that is gone or was never there by itself,
    /// but in Forge it can't say why this one is empty.
    pub(super) fn guard_late(&mut self, code: Code, value: &Value) -> Code {
        let is_late = matches!(self.notes.uses.get(&value.inner().id),
            Some(Use::Member { member, .. }) if matches!(&member.kind, MemberKind::Field(f) if f.is_late));
        if self.for_export || !is_late || self.known.contains_key(&value.inner().id) || self.ty(value.inner().id).class().is_none() {
            return code;
        }
        let code = self.stable(code, self.ty(value.id).clone());
        let message = format!("{} is used before anything filled it", self.shown(value));
        self.push(format!("assert({} != null, {})", code.text, gdc::quoted(&message)));
        code
    }

    /// After `first()`, which promises that there is one.
    pub(super) fn guard_first(&mut self, found: &str) {
        const EMPTY: &str = "first() found nothing: use first_or_null()";
        if self.for_export {
            self.stop_unless(&format!("{found} != null"), EMPTY);
        } else {
            self.push(format!("assert({found} != null, {})", gdc::quoted(EMPTY)));
        }
    }

    /// A value as the user wrote it, for a message.
    pub(super) fn shown(&self, value: &Value) -> String {
        const LONGEST: usize = 40;
        let text = value.span.text(&self.world.project.sources[self.file].text);
        if text.len() > LONGEST || text.contains('\n') { "something here".into() } else { text.to_string() }
    }
}
