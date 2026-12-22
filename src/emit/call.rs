//! Calls, new objects, and the functions Ember adds.

use super::value::{stable, unstable};
use super::{Code, Maker, gdc};
use crate::ast::*;
use crate::check::notes::Use;
use crate::check::world::{Function, Language, MemberKind, from_godot};
use crate::godot::{LeftOut, Parameter};
use crate::types::{ClassId, Type};

/// Godot's functions that take and give anything, and what the ones for one kind of number end in.
const FOR_NUMBERS: &[(&str, bool)] =
    &[("abs", true), ("clamp", true), ("lerp", false), ("max", true), ("min", true), ("sign", true), ("snapped", false), ("wrap", true)];
const FOR_FLOATS: &[&str] = &["ceil", "floor", "round"];

impl Maker<'_, '_> {
    /// The values given to a call, in the order of its parameters.
    fn arguments(&mut self, call: Id, arguments: &[Argument], function: Option<&Function>) -> Vec<String> {
        let values: Vec<&Value> = arguments.iter().map(|a| &a.value).collect();
        let codes = self.in_order(&values);
        let Some(filled) = self.notes.arguments.get(&call).cloned() else { return codes.into_iter().map(|c| c.text).collect() };
        let mut out = Vec::new();
        let last = filled.iter().rposition(|f| f.is_some()).map_or(0, |l| l + 1);
        for (i, place) in filled.iter().take(last).enumerate() {
            out.push(match place {
                Some(place) => codes[*place].text.clone(),
                None => function.and_then(|f| f.parameters.get(i)).map_or_else(|| "null".into(), |p| self.default_code(p)),
            });
        }
        // `print(a, b, c)`: more than it has names for.
        out.extend(codes.iter().enumerate().filter(|(i, _)| !filled.contains(&Some(*i))).map(|(_, c)| c.text.clone()));
        out
    }

    /// What a parameter is when it's left out, for a place outside the function itself.
    pub(super) fn default_code(&mut self, parameter: &Parameter) -> String {
        match &parameter.default {
            Some(LeftOut::Text(text)) => text.to_string(),
            Some(LeftOut::Made(class, name)) => format!("{}.{name}()", self.class_ref(*class)),
            None => "null".into(),
        }
    }

    pub(super) fn call(&mut self, value: &Value, function: &Value, arguments: &[Argument]) -> Code {
        let used = self.notes.uses.get(&function.id).cloned();
        if let Some(Use::Special(name)) = used {
            return match &function.kind {
                ValueKind::Member { target, .. } => self.linq(value, target, name, arguments),
                _ => self.added(value, name, arguments),
            };
        }
        if let Type::Name(ty) = self.ty(function.id).clone() {
            return self.make(value, &ty, arguments);
        }
        let known = match &used {
            Some(Use::Member { member, .. }) => match &member.kind {
                MemberKind::Function(f) => Some(f.clone()),
                _ => None,
            },
            Some(Use::Global(name)) => self.world.godot.globals.get(name.as_str()).and_then(|m| match from_godot(name, None, m).kind {
                MemberKind::Function(f) => Some(f),
                _ => None,
            }),
            _ => None,
        };
        if let Some(Use::Global(name)) = &used {
            return self.global_call(value, name, known.as_deref(), arguments);
        }
        let is_named = matches!(function.kind, ValueKind::Name(_) | ValueKind::Member { .. });
        let is_function = known.is_some() || is_named && matches!(used, Some(Use::ValueMember) | None);
        let ValueKind::Member { target, name, .. } = &function.kind else {
            let code = self.value(function);
            let arguments = self.arguments(value.id, arguments, known.as_deref()).join(", ");
            return unstable(if is_function { format!("{}({arguments})", code.text) } else { format!("{}.call({arguments})", code.text) });
        };
        if matches!(target.kind, ValueKind::Base) {
            return self.base_call(value, used, name, arguments);
        }
        let (mut callee, ty) = if is_function {
            let text = match &used {
                Some(Use::Member { member, state }) => self.member_name(member, state.as_deref()),
                _ => super::names::word(&name.text),
            };
            if let (Type::Name(ty), "values" | "keys" | "size") = (self.ty(target.id).clone(), name.text.as_str())
                && let Type::Enum(id) = *ty
            {
                return self.enum_call(id, &name.text);
            }
            let object = self.object(target);
            (Code { text: format!("{}.{text}", object.text), is_stable: object.is_stable }, None)
        } else {
            let code = self.value(function);
            (Code { text: format!("{}.call", code.text), ..code }, Some(()))
        };
        let place = self.out.len();
        let arguments = self.arguments(value.id, arguments, known.as_deref()).join(", ");
        if self.out.len() > place && !callee.is_stable && ty.is_none() {
            // The object was there first, so it's asked for first.
            let (object, method) = callee.text.rsplit_once('.').expect("it was just put together");
            let line = self.name("t");
            self.out.insert(place, super::Line { number: self.number(), indent: self.indent, text: format!("var {line} = {object}") });
            callee = stable(format!("{line}.{method}"));
        }
        let code = format!("{}({arguments})", callee.text);
        // Godot's own list of keys has no type.
        if let (Type::Dictionary(_), "keys" | "values", Type::List(item)) =
            (self.ty(target.id).solid(), name.text.as_str(), self.ty(value.id).clone())
        {
            return unstable(self.typed_list(&code, &item));
        }
        unstable(code)
    }

    fn enum_call(&mut self, id: crate::types::EnumId, name: &str) -> Code {
        let e = self.world.enumeration(id);
        let text = self.enum_ref(id);
        unstable(match (name, e.is_godot) {
            ("size", _) => e.values.len().to_string(),
            ("keys", _) => {
                let names: Vec<String> = e.values.iter().map(|v| gdc::quoted(v)).collect();
                self.typed_list(&format!("[{}]", names.join(", ")), &Type::Text)
            }
            _ => {
                let values: Vec<String> = e.values.iter().map(|v| format!("{text}.{}", super::names::word(v))).collect();
                self.typed_list(&format!("[{}]", values.join(", ")), &Type::Int)
            }
        })
    }

    fn base_call(&mut self, value: &Value, used: Option<Use>, name: &Name, arguments: &[Argument]) -> Code {
        let Some(Use::Member { member, state }) = used else { return stable("") };
        let MemberKind::Function(function) = &member.kind else { return stable("") };
        let is_godot = member.owner.is_none_or(|o| self.world.script(o).is_none());
        if is_godot && function.callback.is_some() {
            // Godot's own version of `ready()` does nothing, and can't be called.
            return stable("");
        }
        let arguments = self.arguments(value.id, arguments, Some(function)).join(", ");
        let text = self.member_name(&member, state.as_deref());
        let parent = self.world.parent(self.class);
        if state.is_none() && parent.is_some_and(|p| self.has_own_version(p, &name.text)) {
            return unstable(format!("super.__own_{}({arguments})", name.text));
        }
        unstable(format!("super.{text}({arguments})"))
    }

    fn global_call(&mut self, value: &Value, name: &str, function: Option<&Function>, arguments: &[Argument]) -> Code {
        let ty = self.ty(value.id).clone();
        let mut codes = self.arguments(value.id, arguments, function);
        if function.is_some_and(|f| f.is_open) && codes.len() == arguments.len() {
            for (code, argument) in codes.iter_mut().zip(arguments) {
                if let Some(shown) = self.shown_name(&argument.value, code) {
                    *code = shown;
                }
            }
        }
        let known = FOR_NUMBERS.iter().find(|f| f.0 == name && (codes.len() == 2 || !matches!(name, "max" | "min")));
        let name = match (&ty, known) {
            (Type::Float, _) if known.is_some() || FOR_FLOATS.contains(&name) => {
                for (code, argument) in codes.iter_mut().zip(arguments) {
                    if *self.ty(argument.value.id) == Type::Int {
                        *code = format!("float({code})");
                    }
                }
                format!("{name}f")
            }
            (Type::Int, Some((_, true))) => format!("{name}i"),
            _ => name.to_string(),
        };
        unstable(format!("{name}({})", codes.join(", ")))
    }

    /// `Vector3(...)`, `int(...)`, `Kind(1)`
    fn make(&mut self, value: &Value, ty: &Type, arguments: &[Argument]) -> Code {
        if let (Type::Text, [argument]) = (ty, arguments) {
            let code = self.fitted(&argument.value);
            let shown = self.shown_name(&argument.value, &code.text).unwrap_or(code.text);
            return unstable(format!("str({shown})"));
        }
        let codes = self.arguments(value.id, arguments, None);
        if matches!(ty, Type::Enum(_)) {
            return unstable(codes.into_iter().next().unwrap_or_default());
        }
        let name = self.type_ref(ty);
        unstable(format!("{name}({})", codes.join(", ")))
    }

    pub(super) fn new_object(&mut self, value: &Value, arguments: &[Argument], fields: &[(Name, Value)]) -> Code {
        let Some(class) = self.ty(value.id).class() else { return stable("null") };
        let constructor = self.world.line(class).find_map(|c| self.world.script(c).and_then(|c| c.constructor.clone()));
        let arguments = {
            let function = constructor.map(|parameters| Function { parameters, ..Function::empty() });
            self.arguments(value.id, arguments, function.as_ref()).join(", ")
        };
        let class = self.class_ref(class);
        let made = format!("{class}.new({arguments})");
        if fields.is_empty() {
            return unstable(made);
        }
        let name = self.name("t");
        self.push(format!("var {name} := {made}"));
        for (field, given) in fields {
            let given = self.fitted(given);
            self.push(format!("{name}.{} = {}", super::names::word(&field.text), given.text));
        }
        stable(name)
    }

    // What Ember adds

    /// The list a class is on for `find`.
    pub(super) fn group(&self, class: ClassId) -> String {
        let private = self.world.script(class).filter(|c| c.is_private).map(|c| format!("{}_", c.file)).unwrap_or_default();
        format!("&\"__Ember_{private}{}\"", self.world.class_name(class))
    }

    fn added(&mut self, value: &Value, name: &str, arguments: &[Argument]) -> Code {
        let runtime = self.runtime();
        match name {
            "find" | "find_all" => {
                let Some(Type::Name(ty)) = arguments.first().map(|a| self.ty(a.value.id).clone()) else { return stable("null") };
                let Some(class) = ty.class() else { return stable("null") };
                let is_listed = self.world.script(class).is_some_and(|c| c.language == Language::Ember);
                let code = match (is_listed, name == "find") {
                    (true, _) => format!("{runtime}.{name}(self, {})", self.group(class)),
                    (false, true) => format!("{runtime}.search_first(self, {})", self.class_ref(class)),
                    (false, false) => format!("{runtime}.search(self, {}, [], false)", self.class_ref(class)),
                };
                unstable(if name == "find" { code } else { self.typed_list(&code, &ty) })
            }
            "cast_ray" => {
                const DEFAULTS: [&str; 5] = ["", "", "null", "0xFFFFFFFF", "false"];
                let codes = self.in_order(&arguments.iter().map(|a| &a.value).collect::<Vec<_>>());
                let filled = self.notes.arguments.get(&value.id).cloned().unwrap_or_default();
                let every_layer = u32::MAX.to_string();
                let given = |(i, place): (usize, &Option<usize>)| match place {
                    Some(place) => codes[*place].text.clone(),
                    None if i == 3 => every_layer.clone(),
                    None => DEFAULTS[i].to_string(),
                };
                let given: Vec<String> = filled.iter().enumerate().map(given).collect();
                let is_2d = self.ty(value.id).class().is_some_and(|c| self.world.class_name(c) == "RayHit2D");
                unstable(format!("{runtime}.cast_ray_{}(self, {})", if is_2d { "2d" } else { "3d" }, given.join(", ")))
            }
            "next_frame" => stable("Engine.get_main_loop().process_frame"),
            "next_physics_frame" => stable("Engine.get_main_loop().physics_frame"),
            _ => {
                let codes: Vec<String> =
                    self.in_order(&arguments.iter().map(|a| &a.value).collect::<Vec<_>>()).into_iter().map(|c| c.text).collect();
                let code = format!("{name}({})", codes.join(", "));
                unstable(if name == "range" { self.typed_list(&code, &Type::Int) } else { code })
            }
        }
    }

    fn linq(&mut self, value: &Value, target: &Value, name: &str, arguments: &[Argument]) -> Code {
        let runtime = self.runtime();
        let list_type = self.ty(target.id).solid();
        let mut list = self.object(target);
        if matches!(list_type, Type::Value(_)) {
            list.text = format!("Array({})", list.text);
        }
        let ty = self.ty(value.id).clone();
        let first = arguments.first().map(|a| &a.value);
        if name == "of_type" {
            let Some(Type::Name(kind)) = first.map(|f| self.ty(f.id).clone()) else { return stable("null") };
            let code = match kind.class() {
                Some(class) if self.world.script(class).is_some_and(|c| c.is_interface) => {
                    format!("{runtime}.with_function({}, &\"{}\")", list.text, self.marker(class))
                }
                Some(class) => format!("{runtime}.of_type({}, {})", list.text, self.class_ref(class)),
                None => format!("{}.filter(func(__i) -> bool: return __i is {})", list.text, self.type_ref(&kind)),
            };
            return unstable(self.typed_list(&code, &kind));
        }
        let given = first.map(|f| self.then(&mut list, &list_type, |m| m.fitted(f)).text);
        let list = list.text;
        if name == "count" && first.is_some_and(|f| !matches!(f.kind, ValueKind::Lambda { .. })) {
            return unstable(format!("{list}.count({})", given.unwrap_or_default()));
        }
        let given = given.unwrap_or_else(|| "Callable()".into());
        let code = match name {
            "order_by" => format!("{runtime}.order_by({list}, {given}, false)"),
            "order_by_descending" => format!("{runtime}.order_by({list}, {given}, true)"),
            "min_by" => format!("{runtime}.best_by({list}, {given}, false)"),
            "max_by" => format!("{runtime}.best_by({list}, {given}, true)"),
            "distinct" => format!("{runtime}.distinct({list})"),
            "sum" => format!("{runtime}.sum({list}, {given}, {})", self.start_value(&ty)),
            "first" => {
                let found = self.stable(unstable(format!("{runtime}.first_or_null({list}, {given})")), Type::Variant);
                self.guard_first(&found.text);
                return found;
            }
            "group_by" | "to_dictionary" => {
                let Type::Dictionary(pair) = &ty else { return stable("null") };
                let empty = self.typed_dictionary("{}", pair);
                let item = match &pair.1 {
                    Type::List(item) if name == "group_by" => format!(", {}", self.typed_list("[]", item)),
                    _ => String::new(),
                };
                format!("{runtime}.{name}({list}, {given}, {empty}{item})")
            }
            _ => format!("{runtime}.{name}({list}, {given})"),
        };
        unstable(match &ty {
            Type::List(item) => self.typed_list(&code, item),
            _ => code,
        })
    }
}
