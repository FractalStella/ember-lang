//! The checks an exported game has to make itself, because Godot leaves its own out there: without them a call on nothing
//! closes the game. When one fails, the mistake goes to the log and only the running function stops.

use super::{Code, Leave, Maker, gdc};
use crate::ast::{Value, ValueKind};
use crate::check::flow;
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

    /// Before using what is in an object.
    pub(super) fn guard_object(&mut self, code: Code, value: &Value) -> Code {
        let is_late = matches!(self.notes.uses.get(&value.inner().id),
            Some(Use::Member { member, .. }) if matches!(&member.kind, MemberKind::Field(f) if f.is_late));
        if !(self.for_export || is_late) || !self.may_be_missing(value) {
            return code;
        }
        let code = self.stable(code, self.ty(value.id).clone());
        if self.safe.contains(&code.text) {
            return code;
        }
        let name = self.shown(value);
        if is_late && !self.for_export {
            // In Forge a destroyed object is noticed by Godot itself, but it can't say why there is nothing here.
            self.push(format!("assert({} != null, {})", code.text, gdc::quoted(&format!("{name} is used before anything filled it"))));
            return code;
        }
        let why = if is_late { format!("{name} is empty or was destroyed") } else { format!("{name} was destroyed or isn't there") };
        self.stop_unless(&format!("is_instance_valid({})", code.text), &why);
        let is_local = matches!(self.notes.uses.get(&value.inner().id), Some(Use::Local(_))) || code.text.starts_with("__");
        if is_local && code.is_stable {
            self.safe.insert(code.text.clone());
        }
        code
    }

    /// Whether an object could be gone or never there. What was just made, and the object itself, always is there.
    fn may_be_missing(&self, value: &Value) -> bool {
        let value = value.inner();
        let ty = self.ty(value.id);
        if ty.class().is_none() || self.known.contains_key(&value.id) {
            return false;
        }
        match &value.kind {
            ValueKind::This | ValueKind::Base | ValueKind::New { .. } => false,
            _ => !matches!(self.notes.uses.get(&value.id), Some(Use::Autoload(_) | Use::Singleton(_) | Use::Type(_))),
        }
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

    /// Before dividing whole numbers.
    pub(super) fn guard_division(&mut self, divisor: Code, value: &Value) -> Code {
        if !self.for_export || flow::constant(value).is_some() {
            return divisor;
        }
        let divisor = self.stable(divisor, Type::Int);
        self.stop_unless(&format!("{} != 0", divisor.text), "a number was divided by 0");
        divisor
    }

    /// Before reading `list[index]`.
    pub(super) fn guard_index(&mut self, list: Code, index: Code, list_value: &Value, key: &Type) -> (Code, Code) {
        let ty = self.ty(list_value.id).solid();
        let has_places = matches!(ty, Type::List(_) | Type::Text) || matches!(ty, Type::Value(name) if name.starts_with("Packed"));
        let is_dictionary = matches!(ty, Type::Dictionary(_));
        if !self.for_export || !(has_places || is_dictionary) {
            return (list, index);
        }
        let list = self.stable(list, ty.clone());
        let index = self.stable(index, key.clone());
        let name = self.shown(list_value);
        if is_dictionary {
            self.stop_unless(&format!("{}.has({})", list.text, index.text), &format!("{name} doesn't have that key"));
        } else {
            let size = if ty == Type::Text { "length" } else { "size" };
            let good = format!("{1} < {0}.{size}() and {1} >= -{0}.{size}()", list.text, index.text);
            self.stop_unless(&good, &format!("{name} is shorter than that"));
        }
        (list, index)
    }

    /// A value as the user wrote it, for a message.
    pub(super) fn shown(&self, value: &Value) -> String {
        const LONGEST: usize = 40;
        let text = value.span.text(&self.world.project.sources[self.file].text);
        if text.len() > LONGEST || text.contains('\n') { "something here".into() } else { text.to_string() }
    }
}
