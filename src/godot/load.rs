//! Reads `data/godot.txt`, written by `tools/godot_api.py`.
//!
//! `@ global`, `@ value Vector3 float` and `@ class Node3D Node n` start a part. Below them, one line for each member:
//!
//! ```text
//! p position Vector3 [r]                a property, r when it can't be set
//! f get_child(idx:int,all:bool=) Node c a function: s static, v called by Godot, c changes nothing, `=` what it is when left out
//! s body_entered(body:Node3D)           a signal
//! k ZERO Vector3                        a constant
//! e Axis AXIS_X=0,AXIS_Y=1              an enum, or `b` for flags that combine
//! n (x:float,y:float)                   a constructor
//! x * float Vector3                     an operator, the type on its right and what it gives
//! ```
//!
//! Types: `[Node]` a list, `{Color;Color}` a dictionary, `#Error` an enum, `%MouseButtonMask` flags.

use super::*;

impl Godot {
    pub fn load() -> Godot {
        let mut godot = Godot {
            classes: Vec::new(),
            class_ids: HashMap::new(),
            values: HashMap::new(),
            enums: Vec::new(),
            enum_ids: HashMap::new(),
            globals: HashMap::new(),
            singletons: HashMap::new(),
            nullable: NULLABLE.lines().map(|l| l.split("//").next().unwrap_or("").trim()).filter(|l| !l.is_empty()).collect(),
        };
        let parts: Vec<(Vec<&str>, &str)> = API
            .split("\n@ ")
            .skip(1)
            .map(|part| {
                let (head, body) = part.split_once('\n').unwrap_or((part, ""));
                (head.split(' ').collect(), body)
            })
            .collect();
        for (head, body) in &parts {
            if let ["class", name, ..] = head[..] {
                let flags = head.get(3).copied().unwrap_or("");
                godot.class_ids.insert(name, ClassId(godot.classes.len() as u32));
                godot.classes.push(Class {
                    name,
                    parent: None,
                    can_create: flags.contains('n'),
                    is_counted: flags.contains('r'),
                    is_editor: flags.contains('e'),
                    text: body,
                    members: OnceLock::new(),
                });
            }
            // Enums first: anything below may use them.
            let owner = if head[0] == "global" { "" } else { head[1] };
            for line in body.lines().take_while(|l| l.starts_with(['e', 'b'])) {
                godot.add_enum(owner, line);
            }
        }
        for (head, _) in &parts {
            if let ["class", name, parent, ..] = head[..] {
                let id = godot.class_ids[name];
                godot.classes[id.0 as usize].parent = godot.class_ids.get(parent).copied();
            }
        }
        for (head, body) in &parts {
            match head[..] {
                ["global"] => godot.add_globals(body),
                ["value", name, item] => {
                    let value = godot.read_value(name, item, body);
                    godot.values.insert(name, value);
                }
                _ => {}
            }
        }
        godot
    }

    fn add_enum(&mut self, owner: &'static str, line: &'static str) {
        let mut words = line.splitn(3, ' ');
        let is_flags = words.next() == Some("b");
        let name = words.next().unwrap_or("");
        let values = words.next().unwrap_or("").split(',').filter_map(|v| v.split_once('='));
        let values = values.map(|(name, number)| (name, number.parse().unwrap_or(0))).collect();
        let full = if owner.is_empty() { name.to_string() } else { format!("{owner}.{name}") };
        self.enum_ids.insert(full, EnumId(self.enums.len() as u32));
        self.enums.push(Enum { name, owner, values, is_flags });
    }

    fn add_globals(&mut self, body: &'static str) {
        for line in body.lines() {
            if let Some((name, class)) = line.strip_prefix("o ").and_then(|l| l.split_once(' ')) {
                if let Some(id) = self.class_ids.get(class) {
                    self.singletons.insert(name, *id);
                }
            } else {
                for (name, member) in self.read_member("", line) {
                    self.globals.insert(name, member);
                }
            }
        }
    }

    fn read_value(&self, name: &'static str, item: &str, body: &'static str) -> ValueType {
        let mut value = ValueType {
            name,
            item: (item != "-").then(|| self.read_type(item)),
            members: HashMap::new(),
            constructors: Vec::new(),
            operations: Vec::new(),
        };
        for line in body.lines() {
            let mut words = line.split(' ');
            match words.next() {
                Some("n") => value.constructors.push(self.read_parameters(&line[3..line.len() - 1]).0),
                Some("x") => {
                    let (sign, right, gives) = (words.next().unwrap_or(""), words.next().unwrap_or("-"), words.next().unwrap_or(""));
                    let right = (right != "-").then(|| self.read_type(right));
                    value.operations.push(Operation { sign, right, gives: self.read_type(gives) });
                }
                _ => value.members.extend(self.read_member(name, line)),
            }
        }
        value
    }

    pub(super) fn read_members(&self, class: &str, text: &'static str) -> HashMap<&'static str, Member> {
        let mut members: HashMap<_, _> = text.lines().flat_map(|line| self.read_member(class, line)).collect();
        // Godot lists `mouse_mode` as an int, and only `get_mouse_mode()` says which enum it is.
        let enums: Vec<(&str, Type)> = members
            .iter()
            .filter(|(_, member)| matches!(member, Member::Property { ty: Type::Int, .. }))
            .filter_map(|(name, _)| match members.get(format!("get_{name}").as_str()) {
                Some(Member::Function(getter)) if matches!(getter.gives, Some(Type::Enum(_))) => Some((*name, getter.gives.clone()?)),
                _ => None,
            })
            .collect();
        for (name, better) in enums {
            if let Some(Member::Property { ty, .. }) = members.get_mut(name) {
                *ty = better;
            }
        }
        members
    }

    /// The members one line adds: an enum also adds its values.
    fn read_member(&self, owner: &str, line: &'static str) -> Vec<(&'static str, Member)> {
        let Some((mark, rest)) = line.split_once(' ') else { return Vec::new() };
        let name = &rest[..rest.find([' ', '(']).unwrap_or(rest.len())];
        let after = &rest[name.len()..];
        let member = match mark {
            "p" => {
                let mut words = after.trim_start().split(' ');
                let ty = self.read_type(words.next().unwrap_or(""));
                Member::Property { ty: self.maybe_nullable(owner, name, ty), readonly: words.next() == Some("r") }
            }
            "k" => Member::Constant(self.read_type(after.trim_start())),
            "s" => Member::Signal(self.read_parameters(&after[1..after.len() - 1]).0),
            "f" => {
                let (parameters, after) = after[1..].split_once(") ").unwrap_or(("", ""));
                let (gives, flags) = after.split_once(' ').unwrap_or((after, ""));
                let (parameters, is_open) = self.read_parameters(parameters);
                let gives = (gives != "void").then(|| self.maybe_nullable(owner, name, self.read_type(gives)));
                Member::Function(Function {
                    parameters,
                    gives,
                    is_static: flags.contains('s'),
                    is_callback: flags.contains('v'),
                    is_const: flags.contains('c'),
                    is_open,
                })
            }
            "e" | "b" => {
                let full = if owner.is_empty() { name.to_string() } else { format!("{owner}.{name}") };
                let Some(id) = self.enum_ids.get(&full) else { return Vec::new() };
                let values = self.enums[id.0 as usize].values.iter().map(|(v, _)| (*v, Member::Constant(Type::Enum(*id))));
                // `Variant.Type` is known as `Type`, but only through its class. There is no class `Variant` to ask.
                return values.chain(std::iter::once((name, Member::Enum(*id)))).collect();
            }
            _ => return Vec::new(),
        };
        vec![(name, member)]
    }

    fn maybe_nullable(&self, owner: &str, name: &str, ty: Type) -> Type {
        if self.nullable.contains(format!("{owner}.{name}").as_str()) { ty.nullable() } else { ty }
    }

    fn read_parameters(&self, text: &'static str) -> (Arc<[Parameter]>, bool) {
        let mut open = false;
        let mut out = Vec::new();
        for part in text.split(',').filter(|p| !p.is_empty()) {
            let Some((name, ty)) = part.split_once(':') else {
                open = true;
                continue;
            };
            let (ty, default) = ty.split_once('=').map_or((ty, None), |(ty, d)| (ty, Some(d)));
            let mut kind = self.read_type(ty);
            if default == Some("null") {
                kind = kind.nullable();
            }
            let written = default.map(|d| d.replace('<', "(").replace('>', ")").replace('~', ",").replace('`', " "));
            out.push(Parameter {
                name: name.into(),
                ty: kind,
                optional: default.is_some(),
                default: written.map(|d| LeftOut::Text(d.into())),
            });
        }
        (out.into(), open)
    }

    pub(super) fn read_type(&self, text: &str) -> Type {
        if let Some(item) = text.strip_prefix('[') {
            return Type::list(self.read_type(item.trim_end_matches(']')));
        }
        if let Some((key, value)) = text.strip_prefix('{').and_then(|t| t.trim_end_matches('}').split_once(';')) {
            return Type::dictionary(self.read_type(key), self.read_type(value));
        }
        if let Some(name) = text.strip_prefix(['#', '%']) {
            return self.enum_ids.get(name).map_or(Type::Int, |id| Type::Enum(*id));
        }
        match text {
            "int" => Type::Int,
            "float" => Type::Float,
            "bool" => Type::Bool,
            "String" => Type::Text,
            "Variant" => Type::Variant,
            "Array" => Type::list(Type::Variant),
            "Dictionary" => Type::dictionary(Type::Variant, Type::Variant),
            "void" => Type::Void,
            _ => match self.class_ids.get(text) {
                Some(id) => Type::Class(*id),
                None => VALUE_NAMES.iter().find(|n| **n == text).map_or(Type::Variant, |n| Type::Value(n)),
            },
        }
    }
}

/// Every type of `@ value` that Ember doesn't have its own name for.
pub const VALUE_NAMES: &[&str] = &[
    "Vector2",
    "Vector2i",
    "Rect2",
    "Rect2i",
    "Vector3",
    "Vector3i",
    "Transform2D",
    "Vector4",
    "Vector4i",
    "Plane",
    "Quaternion",
    "AABB",
    "Basis",
    "Transform3D",
    "Projection",
    "Color",
    "StringName",
    "NodePath",
    "RID",
    "Callable",
    "Signal",
    "PackedByteArray",
    "PackedInt32Array",
    "PackedInt64Array",
    "PackedFloat32Array",
    "PackedFloat64Array",
    "PackedStringArray",
    "PackedVector2Array",
    "PackedVector3Array",
    "PackedColorArray",
    "PackedVector4Array",
];
