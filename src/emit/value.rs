//! Values. When a value needs lines of its own first, those are pushed before the line that uses it.

use super::{Code, Leave, Line, Maker, gdc};
use crate::ast::*;
use crate::check::notes::Use;
use crate::check::world::MemberKind;
use crate::types::Type;

pub(super) fn stable(text: impl Into<String>) -> Code {
    Code { text: text.into(), is_stable: true }
}

pub(super) fn unstable(text: impl Into<String>) -> Code {
    Code { text: text.into(), is_stable: false }
}

/// A number with a fraction, so that GDScript never takes it for a whole one.
fn float(n: f64) -> String {
    let text = format!("{n:?}");
    if n < 0.0 { format!("({text})") } else { text }
}

impl Maker<'_, '_> {
    /// Puts a value in a variable of its own when reading it again could give something else.
    pub(super) fn stable(&mut self, code: Code, ty: Type) -> Code {
        if code.is_stable {
            return code;
        }
        let place = self.out.len();
        self.hold(place, code, &ty)
    }

    /// The same, at an earlier place among the lines.
    fn hold(&mut self, place: usize, code: Code, ty: &Type) -> Code {
        let name = self.name("t");
        // Godot doesn't let a destroyed object into a variable with a type while playing in Forge.
        let written = if ty.class().is_some() && !self.for_export { "Variant".to_string() } else { self.type_ref(ty) };
        let line = Line { number: self.number(), indent: self.indent, text: format!("var {name}: {written} = {}", code.text) };
        self.out.insert(place, line);
        stable(name)
    }

    /// Runs `make`, and keeps `earlier` as it was before when that needs lines.
    pub(super) fn then<T>(&mut self, earlier: &mut Code, ty: &Type, make: impl FnOnce(&mut Self) -> T) -> T {
        let place = self.out.len();
        let result = make(self);
        if self.out.len() > place && !earlier.is_stable {
            *earlier = self.hold(place, earlier.clone(), ty);
        }
        result
    }

    /// Values that are worked out in this order.
    pub(super) fn in_order(&mut self, values: &[&Value]) -> Vec<Code> {
        let mut out: Vec<Code> = Vec::new();
        for value in values {
            let mut place = self.out.len();
            let code = self.fitted(value);
            if self.out.len() > place {
                for (earlier, from) in out.iter_mut().zip(values).filter(|(e, _)| !e.is_stable) {
                    let ty = self.notes.fits.get(&from.id).unwrap_or(self.ty(from.id)).clone();
                    *earlier = self.hold(place, earlier.clone(), &ty);
                    place += 1;
                }
            }
            out.push(code);
        }
        out
    }

    pub(super) fn append(&mut self, lines: Vec<Line>, deeper: usize) {
        self.out.extend(lines.into_iter().map(|l| Line { indent: l.indent + deeper, ..l }));
    }

    /// A value as the type its place asks for.
    pub(super) fn fitted(&mut self, value: &Value) -> Code {
        let from = self.ty(value.id).clone();
        let Some(to) = self.notes.fits.get(&value.id).cloned() else {
            let code = self.value(value);
            return match self.notes.dropped.get(&value.id) {
                Some(count) => unstable(format!("{}.unbind({count})", code.text)),
                None => code,
            };
        };
        if let (ValueKind::Int(n), Type::Float) = (&value.inner().kind, to.solid()) {
            return stable(float(*n as f64));
        }
        if let (ValueKind::Text(text), Type::Value("StringName")) = (&value.inner().kind, to.solid()) {
            return stable(format!("&{}", gdc::quoted(text)));
        }
        let code = self.value(value);
        self.converted(code, value, &from, &to)
    }

    fn converted(&mut self, code: Code, value: &Value, from: &Type, to: &Type) -> Code {
        if let (Some(class), true) = (from.class(), to.is_nullable() && to.class().is_some()) {
            // A copy of a destroyed object is null.
            let is_kept = match &value.inner().kind {
                ValueKind::Name(_) | ValueKind::Member { .. } | ValueKind::Index { .. } => true,
                // `list.pop_front()`
                ValueKind::Call { function, .. } => matches!(self.notes.uses.get(&function.id), Some(Use::ValueMember)),
                _ => false,
            };
            if is_kept && self.world.can_be_destroyed(class) {
                let code = self.stable(code, from.clone());
                return unstable(format!("({0} if is_instance_valid({0}) else null)", code.text));
            }
            return code;
        }
        let Some(change) = self.change(&from.solid(), &to.solid()) else { return code };
        if from.is_nullable() {
            let code = self.stable(code, from.clone());
            return Code { text: format!("(null if {0} == null else {1})", code.text, change(&code.text)), is_stable: code.is_stable };
        }
        Code { text: change(&code.text), is_stable: code.is_stable }
    }

    /// How a value of one type becomes another. `None` when Godot needs nothing.
    #[allow(clippy::type_complexity)] // A function that writes a call around some code.
    fn change(&mut self, from: &Type, to: &Type) -> Option<Box<dyn Fn(&str) -> String>> {
        let call = |name: &str| -> Option<Box<dyn Fn(&str) -> String>> {
            let name = name.to_string();
            Some(Box::new(move |code| format!("{name}({code})")))
        };
        match (from, to) {
            (Type::Int, Type::Float) => call("float"),
            (Type::Text, Type::Value(name @ ("StringName" | "NodePath"))) => call(name),
            (Type::Value("StringName" | "NodePath"), Type::Text) => call("String"),
            (Type::Value(a), Type::Value(b)) if a != b && *b != "Callable" && *b != "Signal" => call(b),
            (Type::List(_), Type::Value(name)) => call(name),
            (Type::Value(_), Type::List(item)) => match self.item_kind(item) {
                Some(kind) => Some(Box::new(move |code| format!("Array(Array({code}), {kind})"))),
                None => call("Array"),
            },
            (Type::Function(a), Type::Function(b)) if a.parameters.len() < b.parameters.len() => {
                let extra = b.parameters.len() - a.parameters.len();
                Some(Box::new(move |code| format!("{code}.unbind({extra})")))
            }
            _ => None,
        }
    }

    /// A value for a variable that was just declared with its type: a list written out needs no type of its own then.
    pub(super) fn first_value(&mut self, value: &Value, declared: &Type) -> Code {
        if declared == self.ty(value.id) {
            match &value.inner().kind {
                ValueKind::List(items) => return self.list(items),
                ValueKind::Dictionary(pairs) => return self.dictionary(pairs),
                _ => {}
            }
        }
        self.fitted(value)
    }

    pub(super) fn value(&mut self, value: &Value) -> Code {
        if let Some(known) = self.known.get(&value.id) {
            return known.clone();
        }
        if let Some(link) = self.safe_link(value) {
            return self.safe_chain(value, link);
        }
        match &value.kind {
            ValueKind::Int(n) => stable(if *n < 0 { format!("({n})") } else { n.to_string() }),
            ValueKind::Float(n) | ValueKind::Seconds(n) => stable(float(*n)),
            ValueKind::Degrees(n) => stable(float(n.to_radians())),
            ValueKind::Text(text) => stable(gdc::quoted(text)),
            ValueKind::Bool(b) => stable(b.to_string()),
            ValueKind::Null | ValueKind::Missing => stable("null"),
            ValueKind::This | ValueKind::Base => stable("self"),
            ValueKind::Filled(pieces) => self.filled(pieces),
            ValueKind::Name(name) => self.name_value(value, name),
            ValueKind::Node { path, .. } => self.node(value, path),
            ValueKind::Member { target, name, .. } => self.member(value, target, name),
            ValueKind::Call { function, arguments } => self.call(value, function, arguments),
            ValueKind::Index { target, index } => {
                let ty = self.ty(target.id).clone();
                let mut list = self.value(target);
                let index_code = self.then(&mut list, &ty, |m| m.fitted(index));
                let key = self.notes.fits.get(&index.id).unwrap_or(self.ty(index.id)).clone();
                let (list, index) = self.guard_index(list, index_code, target, &key);
                unstable(format!("{}[{}]", list.text, index.text))
            }
            ValueKind::Prefix { operator, value: inner } => {
                let code = self.value(inner);
                let sign = if *operator == Operator::Not { "not " } else { operator.text() };
                Code { text: format!("({sign}{})", code.text), ..code }
            }
            ValueKind::Binary { operator, left, right } => self.binary(*operator, left, right),
            ValueKind::In { not, item, list } => {
                let codes = self.in_order(&[&**item, &**list]);
                let found = format!("({} in {})", codes[0].text, codes[1].text);
                unstable(if *not { format!("(not {found})") } else { found })
            }
            ValueKind::Is { value: inner, not, .. } => self.is(value, inner, *not),
            ValueKind::As { value: inner, .. } => self.convert(value, inner),
            ValueKind::Choice { condition, yes, no } => {
                let condition = self.value(condition);
                self.either(&condition.text, self.ty(value.id).clone(), |m| m.fitted(yes), |m| m.fitted(no))
            }
            ValueKind::Fallback { value: first, otherwise } => {
                let ty = self.ty(first.id).clone();
                let first = self.value(first);
                let first = self.stable(first, ty.clone());
                let there = self.is_there(&first.text, &ty);
                self.either(&there, self.ty(value.id).clone(), |_| first, |m| m.fitted(otherwise))
            }
            ValueKind::Await(inner) => self.wait(value, inner),
            ValueKind::AwaitTween(tween) => {
                let signal = self.tween(tween);
                self.push(format!("await {signal}"));
                self.after_wait();
                stable("")
            }
            ValueKind::List(items) => {
                let Type::List(item) = self.ty(value.id).clone() else { return self.list(items) };
                let code = self.list(items);
                unstable(self.typed_list(&code.text, &item))
            }
            ValueKind::Dictionary(pairs) => {
                let Type::Dictionary(pair) = self.ty(value.id).clone() else { return self.dictionary(pairs) };
                let code = self.dictionary(pairs);
                unstable(self.typed_dictionary(&code.text, &pair))
            }
            ValueKind::New { arguments, fields, .. } => self.new_object(value, arguments, fields),
            ValueKind::Lambda { parameters, body, .. } => self.lambda(value, parameters, body),
            ValueKind::Switch { value: subject, arms } => self.switch_value(value, subject, arms),
            ValueKind::Group(inner) => self.value(inner),
        }
    }

    /// The code that says whether there is something in a value.
    pub(super) fn is_there(&self, code: &str, ty: &Type) -> String {
        if ty.class().is_some() { format!("is_instance_valid({code})") } else { format!("({code} != null)") }
    }

    fn list(&mut self, items: &[Value]) -> Code {
        let codes: Vec<String> = self.in_order(&items.iter().collect::<Vec<_>>()).into_iter().map(|c| c.text).collect();
        unstable(format!("[{}]", codes.join(", ")))
    }

    fn dictionary(&mut self, pairs: &[(Value, Value)]) -> Code {
        let all: Vec<&Value> = pairs.iter().flat_map(|(k, v)| [k, v]).collect();
        let codes: Vec<String> = self.in_order(&all).chunks(2).map(|c| format!("{}: {}", c[0].text, c[1].text)).collect();
        unstable(format!("{{{}}}", codes.join(", ")))
    }

    // `a?.b`

    /// The first `?.` in a chain that isn't dealt with yet.
    pub(super) fn safe_link<'v>(&self, value: &'v Value) -> Option<&'v Value> {
        match &value.kind {
            ValueKind::Member { target, safe, .. } => {
                self.safe_link(target).or((*safe && !self.known.contains_key(&target.id)).then_some(&**target))
            }
            ValueKind::Call { function, .. } => self.safe_link(function),
            ValueKind::Index { target, .. } => self.safe_link(target),
            _ => None,
        }
    }

    /// Skips the rest of the chain when there is nothing before the `?.`.
    fn safe_chain(&mut self, value: &Value, link: &Value) -> Code {
        let ty = self.ty(link.id).clone();
        let code = self.value(link);
        let code = self.stable(code, ty.clone());
        let there = self.is_there(&code.text, &ty);
        self.known.insert(link.id, code);
        let gives = self.ty(value.id).clone();
        if matches!(gives, Type::Void | Type::Unknown) {
            self.push(format!("if {there}:"));
            self.deeper(|m| {
                let rest = m.value(value);
                m.push(if rest.text.is_empty() { "pass".into() } else { rest.text });
            });
            return stable("");
        }
        self.either(&there, gives.nullable(), |m| m.value(value), |_| stable("null"))
    }

    /// One of two values. Only the one that is needed is worked out.
    pub(super) fn either(
        &mut self,
        condition: &str,
        ty: Type,
        yes: impl FnOnce(&mut Self) -> Code,
        no: impl FnOnce(&mut Self) -> Code,
    ) -> Code {
        let safe = self.safe.clone();
        let (yes, yes_lines) = self.apart(yes);
        self.safe.clone_from(&safe);
        let (no, no_lines) = self.apart(no);
        self.safe = safe;
        if yes_lines.is_empty() && no_lines.is_empty() {
            return unstable(format!("({} if {condition} else {})", yes.text, no.text));
        }
        let name = self.name("t");
        let written = self.type_ref(&if ty.class().is_some() { Type::Variant } else { ty });
        self.push(format!("var {name}: {written}"));
        self.push(format!("if {condition}:"));
        self.append(yes_lines, 1);
        self.deeper(|m| m.push(format!("{name} = {}", yes.text)));
        self.push("else:");
        self.append(no_lines, 1);
        self.deeper(|m| m.push(format!("{name} = {}", no.text)));
        stable(name)
    }

    fn binary(&mut self, operator: Operator, left: &Value, right: &Value) -> Code {
        if matches!(operator, Operator::And | Operator::Or) {
            let first = self.value(left);
            let safe = self.safe.clone();
            let (second, lines) = self.apart(|m| m.value(right));
            self.safe = safe;
            if lines.is_empty() {
                return unstable(format!("({} {} {})", first.text, operator.text(), second.text));
            }
            let name = self.name("t");
            self.push(format!("var {name}: bool = {}", first.text));
            self.push(if operator == Operator::And { format!("if {name}:") } else { format!("if not {name}:") });
            self.append(lines, 1);
            self.deeper(|m| m.push(format!("{name} = {}", second.text)));
            return stable(name);
        }
        let codes = self.in_order(&[left, right]);
        let (a, mut b) = (codes[0].clone(), codes[1].clone());
        let types = (self.ty(left.id).solid(), self.ty(right.id).solid());
        if matches!(operator, Operator::Equal | Operator::NotEqual) {
            let question = self.equal((&a.text, &types.0), (&b.text, &types.1), operator);
            return Code { text: question, is_stable: a.is_stable && b.is_stable };
        }
        let is_whole = types.0 == Type::Int && types.1 == Type::Int;
        let mut a = a;
        if is_whole && matches!(operator, Operator::Divide | Operator::Remainder) {
            b = self.then(&mut a, &Type::Int, |m| m.guard_division(b, right));
        }
        let text = self.operation(operator, &a.text, &b.text, is_whole, types.0.is_number());
        Code { text, is_stable: a.is_stable && b.is_stable }
    }

    /// `==` or `!=`. A value that could be anything is compared with care.
    fn equal(&mut self, a: (&str, &Type), b: (&str, &Type), operator: Operator) -> String {
        let could_differ = |a: &Type, b: &Type| *a == Type::Variant && *b != Type::Null;
        if could_differ(a.1, b.1) || could_differ(b.1, a.1) {
            let not = if operator == Operator::NotEqual { "not " } else { "" };
            return format!("({not}{}.same({}, {}))", self.runtime(), a.0, b.0);
        }
        format!("({} {} {})", a.0, operator.text(), b.0)
    }

    pub(super) fn operation(&self, operator: Operator, a: &str, b: &str, is_whole: bool, is_number: bool) -> String {
        match operator {
            Operator::Remainder if is_number && !is_whole => format!("fmod({a}, {b})"),
            _ => format!("({a} {} {b})", operator.text()),
        }
    }

    // Types

    /// A variable without a type, so that Godot doesn't refuse a question whose answer it thinks it knows.
    fn loose(&mut self, value: &Value) -> Code {
        let code = self.value(value);
        if *self.ty(value.id) == Type::Variant && code.is_stable { code } else { self.stable(unstable(code.text), Type::Variant) }
    }

    /// The question whether a value is of a type.
    fn is_kind(&mut self, code: &str, ty: &Type) -> String {
        match ty {
            Type::Class(id) if self.world.script(*id).is_some_and(|c| c.is_interface) => {
                format!("(is_instance_valid({code}) and {code}.has_method(&\"{}\"))", self.marker(*id))
            }
            Type::Class(id) => {
                let class = self.class_ref(*id);
                format!("(is_instance_valid({code}) and {code} is {class})")
            }
            _ => {
                let kind = self.type_ref(&if matches!(ty, Type::Enum(_)) { Type::Int } else { ty.clone() });
                format!("({code} is {kind})")
            }
        }
    }

    /// The function that every class with an interface has, so that it can be asked for.
    pub(super) fn marker(&self, interface: crate::types::ClassId) -> String {
        format!("__is_{}", self.world.class_name(interface))
    }

    fn is(&mut self, value: &Value, inner: &Value, not: bool) -> Code {
        let ValueKind::Is { ty: written, .. } = &value.kind else { return stable("false") };
        let ty = self.written_type(written);
        let code = if ty.class().is_some() {
            let from = self.ty(inner.id).clone();
            let code = self.value(inner);
            self.stable(code, from)
        } else {
            self.loose(inner)
        };
        let question = self.is_kind(&code.text, &ty);
        unstable(if not { format!("(not {question})") } else { question })
    }

    fn convert(&mut self, value: &Value, inner: &Value) -> Code {
        let ty = self.ty(value.id).solid();
        let from = self.ty(inner.id).clone();
        if from.solid() == ty && ty.class().is_none() {
            return self.value(inner);
        }
        if ty == Type::Variant {
            return self.value(inner);
        }
        let code = if ty.class().is_some() {
            let code = self.value(inner);
            self.stable(code, from)
        } else {
            self.loose(inner)
        };
        unstable(self.fitting(&code.text, &ty, 0))
    }

    /// `code` as a value of a type, or null when it isn't one. `depth` counts the lists around it.
    fn fitting(&mut self, code: &str, ty: &Type, depth: usize) -> String {
        match ty {
            Type::Int | Type::Enum(_) => format!("{}.whole({code})", self.runtime()),
            Type::Float => format!("(float({code}) if {code} is int or {code} is float else null)"),
            Type::Text => format!("(str({code}) if {code} is String or {code} is StringName else null)"),
            Type::Class(id) if self.world.script(*id).is_none_or(|c| !c.is_interface) => {
                let class = self.class_ref(*id);
                format!("({code} as {class} if is_instance_valid({code}) else null)")
            }
            Type::List(item) if self.item_kind(item).is_some() => {
                let (empty, item) = (self.typed_list("[]", item), self.fitting_part(item, false, depth));
                format!("{}.as_list({code}, {empty}, {item})", self.runtime())
            }
            Type::Dictionary(pair) if self.item_kind(&pair.0).is_some() || self.item_kind(&pair.1).is_some() => {
                let empty = self.typed_dictionary("{}", pair);
                let (key, value) = (self.fitting_part(&pair.0, true, depth), self.fitting_part(&pair.1, false, depth));
                format!("{}.as_dictionary({code}, {empty}, {key}, {value})", self.runtime())
            }
            _ => format!("({code} if {} else null)", self.is_kind(code, ty)),
        }
    }

    /// The function that makes a part of a list or dictionary fit. JSON has only texts as keys, so there a number may be one.
    fn fitting_part(&mut self, ty: &Type, is_key: bool, depth: usize) -> String {
        let part = format!("__part{depth}");
        let solid = ty.solid();
        let fitting = match &solid {
            Type::Variant => part.clone(),
            Type::Int | Type::Enum(_) if is_key => format!("{}.whole_key({part})", self.runtime()),
            _ => self.fitting(&part, &solid, depth + 1),
        };
        format!("(func({part}: Variant) -> Variant: return {fitting})")
    }

    /// A type as written somewhere in this file.
    pub(super) fn written_type(&self, written: &TypeRef) -> Type {
        let place = crate::check::world::Place { file: self.file, class: Some(self.class) };
        self.world.resolve(written, place, &mut crate::check::Problems::default())
    }

    /// The name of a type as a value.
    pub(super) fn type_value(&mut self, ty: &Type) -> Code {
        stable(self.type_ref(ty))
    }

    // Texts

    fn filled(&mut self, pieces: &[FilledPiece]) -> Code {
        let values: Vec<&Value> =
            pieces.iter().filter_map(|p| if let FilledPiece::Value { value, .. } = p { Some(value) } else { None }).collect();
        let mut codes = self.in_order(&values).into_iter();
        let mut out = Vec::new();
        for piece in pieces {
            match piece {
                FilledPiece::Text(text) if text.is_empty() => {}
                FilledPiece::Text(text) => out.push(gdc::quoted(text)),
                FilledPiece::Value { value, format } => {
                    let code = codes.next().map_or_else(String::new, |c| c.text);
                    out.push(match format {
                        Some(format) => format!("{}.text({code}, {})", self.runtime(), gdc::quoted(format)),
                        None if *self.ty(value.id) == Type::Text => code,
                        None => match self.shown_name(value, &code) {
                            Some(name) => format!("str({name})"),
                            None => format!("str({code})"),
                        },
                    });
                }
            }
        }
        match out.len() {
            0 => stable("\"\""),
            1 => unstable(out.remove(0)),
            _ => unstable(format!("({})", out.join(" + "))),
        }
    }

    /// Enums and states are shown by their name. `None` for anything else.
    pub(super) fn shown_name(&mut self, value: &Value, code: &str) -> Option<String> {
        match self.ty(value.id).clone() {
            Type::Enum(id) if !self.world.enumeration(id).is_godot => Some(format!("{}.find_key({code})", self.enum_ref(id))),
            Type::Value("state") => {
                let owner = match &value.inner().kind {
                    ValueKind::Member { target, .. } => self.ty(target.id).class().unwrap_or(self.class),
                    _ => self.class,
                };
                let names: Vec<String> = self.world.state_names(owner).iter().map(|n| gdc::quoted(n)).collect();
                Some(format!("[\"none\", {}][{code}]", names.join(", ")))
            }
            _ => None,
        }
    }

    // Names

    fn name_value(&mut self, value: &Value, name: &str) -> Code {
        match self.notes.uses.get(&value.id).cloned() {
            Some(Use::Local(id)) => {
                let local = self.notes.locals[&id].clone();
                let name = self.local_name(&local);
                if local.is_shared { unstable(format!("{name}.v")) } else { stable(name) }
            }
            Some(Use::Member { member, state }) => {
                let text = self.member_name(&member, state.as_deref());
                match &member.kind {
                    MemberKind::Constant(_) => stable(text),
                    MemberKind::Enum(id) => stable(self.enum_ref(*id)),
                    MemberKind::Function(_) if self.is_taken(&member.name) && !member.is_static => stable(format!("self.{text}")),
                    MemberKind::Function(_) => stable(text),
                    _ => unstable(text),
                }
            }
            Some(Use::CurrentState) => unstable("state"),
            Some(Use::State(name)) => stable(self.state_number(self.class, &name)),
            Some(Use::Type(ty)) => self.type_value(&ty),
            Some(Use::Autoload(name) | Use::Singleton(name) | Use::Global(name)) => stable(super::names::word(&name)),
            _ => stable(super::names::word(name)),
        }
    }

    /// Whether GDScript has a function of its own with this name, which it would call instead.
    pub(super) fn is_taken(&self, name: &str) -> bool {
        const MORE: &[&str] = &[
            "Color8",
            "assert",
            "char",
            "convert",
            "dict_to_inst",
            "get_stack",
            "inst_to_dict",
            "is_instance_of",
            "len",
            "load",
            "ord",
            "preload",
            "print_debug",
            "print_stack",
            "range",
            "str",
            "type_exists",
        ];
        MORE.contains(&name) || self.world.godot.globals.contains_key(name)
    }

    pub(super) fn state_number(&self, class: crate::types::ClassId, name: &str) -> String {
        let place = self.world.state_names(class).iter().position(|n| *n == name);
        (place.map_or(0, |p| p + 1)).to_string()
    }

    fn node(&mut self, value: &Value, path: &str) -> Code {
        let ValueKind::Node { unique, .. } = &value.kind else { return stable("null") };
        let may_miss = self.ty(value.id).is_nullable() || self.notes.fits.get(&value.id).is_some_and(|t| t.is_nullable());
        let function = if may_miss { "get_node_or_null" } else { "get_node" };
        let sign = if *unique { "%" } else { "" };
        unstable(format!("{function}({})", gdc::quoted(&format!("{sign}{path}"))))
    }

    /// What stands before a dot, checked if need be.
    pub(super) fn object(&mut self, target: &Value) -> Code {
        if let Type::Name(ty) = self.ty(target.id).clone() {
            return self.type_value(&ty);
        }
        let code = self.value(target);
        self.guard_object(code, target)
    }

    /// The name of the field whose own `set` or `get` is being made, when that is what the value is.
    pub(super) fn own_field<'v>(&self, value: &'v Value) -> Option<&'v str> {
        let name = match &value.inner().kind {
            ValueKind::Name(name) => name,
            ValueKind::Member { target, name, .. } if matches!(target.kind, ValueKind::This) => &name.text,
            _ => return None,
        };
        let is_member = matches!(self.notes.uses.get(&value.inner().id), Some(Use::Member { .. }));
        let is_own = is_member && self.function.split_once(' ').is_some_and(|(_, own)| own == name);
        is_own.then_some(name)
    }

    fn member(&mut self, value: &Value, target: &Value, name: &Name) -> Code {
        let used = self.notes.uses.get(&value.id).cloned();
        if let Some(Use::State(state)) = &used {
            let class = match self.ty(target.id) {
                Type::Name(ty) => ty.class(),
                _ => None,
            };
            return stable(self.state_number(class.unwrap_or(self.class), state));
        }
        if let Some(Use::Member { member, .. }) = &used
            && let MemberKind::Enum(id) = &member.kind
        {
            return stable(self.enum_ref(*id));
        }
        let text = match &used {
            Some(Use::Member { member, state }) => self.member_name(member, state.as_deref()),
            _ => super::names::word(&name.text),
        };
        if matches!(target.kind, ValueKind::This) {
            // Inside `set`, only the bare name doesn't call `set` again.
            return unstable(if self.own_field(value).is_some() { text } else { format!("self.{text}") });
        }
        let is_type = matches!(self.ty(target.id), Type::Name(_));
        let object = self.object(target);
        Code {
            text: format!("{}.{text}", object.text),
            is_stable: is_type && !matches!(used, Some(Use::Member { member, .. }) if matches!(member.kind, MemberKind::Field(_))),
        }
    }

    // Waiting

    /// Whether the code being made is written in a state, so that leaving the state ends it.
    pub(super) fn in_state(&self) -> bool {
        self.state.is_some()
    }

    fn wait(&mut self, value: &Value, inner: &Value) -> Code {
        let ty = self.ty(value.id).clone();
        let is_time = matches!(self.notes.fits.get(&inner.id), Some(Type::Float)) && ty == Type::Void;
        let code = if is_time {
            let time = self.fitted(inner);
            if self.is_static {
                let runtime = self.runtime();
                format!("{runtime}.seconds({})", time.text)
            } else {
                format!("__clock.seconds({}, {})", time.text, self.in_state())
            }
        } else {
            self.value(inner).text
        };
        if code.is_empty() {
            return stable("");
        }
        if matches!(ty, Type::Void | Type::Unknown) {
            self.push(format!("await {code}"));
            self.after_wait();
            return stable("");
        }
        let name = self.name("t");
        let written = self.type_ref(&if ty.class().is_some() { Type::Variant } else { ty });
        self.push(format!("var {name}: {written} = await {code}"));
        self.after_wait();
        stable(name)
    }

    /// Ends the function when its state was left meanwhile.
    fn after_wait(&mut self) {
        self.safe.clear();
        if self.watches_state {
            let runtime = self.runtime();
            self.push("if __clock.visit != __here:");
            self.deeper(|m| m.push(format!("await {runtime}.Clock.never()")));
        }
    }

    // Small functions

    fn lambda(&mut self, value: &Value, parameters: &[(Id, Name)], body: &Body) -> Code {
        let gives = match self.ty(value.id) {
            Type::Function(signature) => signature.gives.clone(),
            _ => Type::Void,
        };
        let ids: Vec<Id> = parameters.iter().map(|p| p.0).collect();
        let leave = if gives == Type::Void { Leave::Nothing } else { Leave::Value(gives) };
        unstable(self.function_text(&ids, leave, |m| m.body(body)))
    }

    /// A small function as text. `make` writes its body.
    pub(super) fn function_text(&mut self, parameters: &[Id], leave: Leave, make: impl FnOnce(&mut Self)) -> String {
        let mut written = Vec::new();
        let mut boxes = Vec::new();
        for id in parameters {
            let (text, boxed) = self.parameter(*id);
            written.push(text);
            boxes.extend(boxed);
        }
        let gives = match &leave {
            Leave::Nothing => " -> void".to_string(),
            Leave::Every => " -> bool".to_string(),
            Leave::Value(ty) => match self.type_ref(ty) {
                ty if ty == "Variant" => String::new(),
                ty => format!(" -> {ty}"),
            },
        };
        let around = if leave == Leave::Every { vec![super::Around::Every] } else { Vec::new() };
        let before = (
            std::mem::replace(&mut self.leave, leave),
            std::mem::replace(&mut self.around, around),
            std::mem::take(&mut self.safe),
            self.watches_state,
            std::mem::replace(&mut self.is_later, true),
            (self.line, self.is_quiet),
            std::mem::take(&mut self.indent),
        );
        let ((), lines) = self.apart(|m| {
            m.body_lines(|m| {
                m.quietly(|m| boxes.into_iter().for_each(|b| m.push(b)));
                make(m);
                m.close();
            });
        });
        (self.leave, self.around, self.safe, self.watches_state, self.is_later, (self.line, self.is_quiet), self.indent) = before;
        let lines = super::render(&lines);
        format!("(func({}){gives}:\n{lines}{1}{2}{1})", written.join(", "), gdc::LINE, self.number())
    }

    /// A parameter, and the line that makes it shared when a small function uses it too.
    pub(super) fn parameter(&mut self, id: Id) -> (String, Option<String>) {
        let Some(local) = self.notes.locals.get(&id).cloned() else {
            return (self.name("unused"), None);
        };
        let name = self.local_name(&local);
        let ty = self.type_ref(&local.ty);
        if local.is_shared {
            let boxed = self.boxed(&local.ty);
            return (format!("__p_{}: {ty}", local.name), Some(format!("var {name} := {boxed}.new(__p_{})", local.name)));
        }
        (format!("{name}: {ty}"), None)
    }

    /// The little class that holds a shared variable of this type.
    pub(super) fn boxed(&mut self, ty: &Type) -> String {
        let written = self.type_ref(ty);
        if let Some(name) = self.boxes.get(&written) {
            return name.clone();
        }
        let name = format!("__Box{}_{}", self.file, self.boxes.len());
        self.boxes.insert(written, name.clone());
        name
    }

    fn switch_value(&mut self, value: &Value, subject: &Value, arms: &[(Vec<Value>, Value)]) -> Code {
        let subject_type = self.ty(subject.id).clone();
        let code = self.value(subject);
        let subject = self.stable(code, subject_type.clone());
        let ty = self.ty(value.id).clone();
        // The `default` goes last. An enum without one has every value, so its last arm needs no question.
        let (mut asked, mut rest): (Vec<_>, Vec<_>) = arms.iter().partition(|a| !a.0.is_empty());
        if rest.is_empty() {
            rest.extend(asked.pop());
        }
        self.arms((&subject.text, &subject_type), &ty, &asked, rest.first().map(|a| &a.1))
    }

    fn arms(&mut self, subject: (&str, &Type), ty: &Type, asked: &[&(Vec<Value>, Value)], otherwise: Option<&Value>) -> Code {
        let Some((first, rest)) = asked.split_first() else {
            return otherwise.map_or_else(|| stable("null"), |v| self.fitted(v));
        };
        let question = self.is_one_of(subject, &first.0);
        self.either(&question, ty.clone(), |m| m.fitted(&first.1), |m| m.arms(subject, ty, rest, otherwise))
    }

    /// Whether what a `switch` looks at is one of these.
    pub(super) fn is_one_of(&mut self, subject: (&str, &Type), patterns: &[Value]) -> String {
        let mut tests = Vec::new();
        for pattern in patterns {
            let (code, ty) = (self.value(pattern).text, self.ty(pattern.id).clone());
            tests.push(self.equal(subject, (&code, &ty), Operator::Equal));
        }
        format!("({})", tests.join(" or "))
    }
}
