//! How types, classes and members are called in the code that is made.

use super::{Maker, gdc};
use crate::check::notes::Local;
use crate::check::world::{Language, Member, MemberKind, World};
use crate::types::{ClassId, Type};

/// Functions of Godot that the made code calls, so a local variable can't take their names.
const CALLED: &[&str] = &[
    "Array",
    "Dictionary",
    "bool",
    "clampf",
    "clampi",
    "float",
    "fmod",
    "int",
    "is_instance_valid",
    "push_error",
    "str",
    "get_tree",
    "len",
];

/// Whether other scripts can use a class by its name alone. Not when an autoload has that name.
pub fn has_global_name(world: &World, id: ClassId) -> bool {
    world.script(id).is_none_or(|c| !world.autoloads.contains_key(&c.name) && c.small.is_none() && c.outer.is_none() && !c.is_private)
}

/// A name of the user's, also when GDScript needs that word itself.
pub fn word(name: &str) -> String {
    if gdc::is_keyword(name) { format!("{}{name}", gdc::NAME) } else { name.to_string() }
}

impl Maker<'_, '_> {
    /// A constant for a script that has no name of its own.
    fn file_name(&mut self, path: &str) -> String {
        if let Some(name) = self.files.get(path) {
            return name.clone();
        }
        // With the class in it: a parent and its child can't both have a constant with one name.
        let plain: String = path.trim_start_matches("res://").chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
        let name = format!("__{}_{}_{plain}", self.file, self.files.len());
        self.files.insert(path.to_string(), name.clone());
        name
    }

    /// The constant for Ember's runtime. With the file in it, because a parent and its child can't share the name.
    pub(super) fn runtime(&self) -> String {
        format!("__Ember{}", self.file)
    }

    pub(super) fn class_ref(&mut self, id: ClassId) -> String {
        let world = self.world;
        let Some(class) = world.script(id) else { return world.class_name(id).to_string() };
        match class.language {
            Language::Runtime => format!("{}.{}", self.runtime(), class.name),
            Language::Ember => match class.small {
                Some(_) if class.file == self.file => class.name.clone(),
                Some(_) => {
                    let main = world.by_path.get(&class.path).copied().filter(|m| has_global_name(world, *m));
                    let outer = main.map_or_else(|| self.file_name(&class.path), |m| world.class_name(m).to_string());
                    format!("{outer}.{}", class.name)
                }
                None if has_global_name(world, id) => class.name.clone(),
                None => self.file_name(&class.path),
            },
            Language::GDScript | Language::CSharp => match class.outer {
                Some(outer) => format!("{}.{}", self.class_ref(outer), class.name),
                None if world.class_named(&class.name, usize::MAX) == Some(id) => class.name.clone(),
                None => self.file_name(&class.path),
            },
        }
    }

    pub(super) fn type_ref(&mut self, ty: &Type) -> String {
        match ty {
            Type::Unknown | Type::Variant | Type::Null | Type::Name(_) => "Variant".into(),
            Type::Void => "void".into(),
            Type::Bool => "bool".into(),
            Type::Int | Type::Value("state") => "int".into(),
            Type::Float => "float".into(),
            Type::Text => "String".into(),
            Type::Value(name) => (*name).into(),
            Type::Function(_) => "Callable".into(),
            Type::Signal(_) => "Signal".into(),
            Type::Enum(id) => self.enum_ref(*id),
            Type::Class(id) if self.world.script(*id).is_some_and(|c| c.is_interface) => "Object".into(),
            Type::Class(id) => self.class_ref(*id),
            Type::List(item) => match self.item_ref(item) {
                Some(item) => format!("Array[{item}]"),
                None => "Array".into(),
            },
            Type::Dictionary(pair) => {
                let (key, value) = (self.item_ref(&pair.0), self.item_ref(&pair.1));
                if key.is_none() && value.is_none() {
                    return "Dictionary".into();
                }
                let or_any = |t: Option<String>| t.unwrap_or_else(|| "Variant".into());
                format!("Dictionary[{}, {}]", or_any(key), or_any(value))
            }
            Type::Nullable(inner) if inner.class().is_some() => self.type_ref(inner),
            Type::Nullable(_) => "Variant".into(),
        }
    }

    /// What is in a list. GDScript can't write a list of typed lists, so those are plain. `None` for anything.
    fn item_ref(&mut self, item: &Type) -> Option<String> {
        match item {
            Type::List(_) => Some("Array".into()),
            Type::Dictionary(_) => Some("Dictionary".into()),
            _ => Some(self.type_ref(item)).filter(|t| t != "Variant"),
        }
    }

    pub(super) fn enum_ref(&mut self, id: crate::types::EnumId) -> String {
        let world = self.world;
        let e = world.enumeration(id);
        // GDScript takes `Key` for Godot's own, also in a class with a `Key`.
        let is_taken = !e.is_godot && world.godot.globals.contains_key(e.name.as_str());
        match e.owner {
            // The small classes of a file see what is in its main one.
            Some(owner)
                if !is_taken && world.script(owner).is_some_and(|c| c.file == self.file && (owner == self.class || c.small.is_none())) =>
            {
                e.name.clone()
            }
            Some(owner) => format!("{}.{}", self.class_ref(owner), e.name),
            None if e.path.is_empty() => e.name.clone(),
            None if !is_taken && e.path == world.project.sources[self.file].path => e.name.clone(),
            None => {
                let main = world.by_path.get(&e.path).copied().filter(|m| has_global_name(world, *m));
                let outer = main.map_or_else(|| self.file_name(&e.path), |m| world.class_name(m).to_string());
                format!("{outer}.{}", e.name)
            }
        }
    }

    /// The last three parameters of Godot's `Array(...)`: what a typed list holds.
    pub(super) fn item_kind(&mut self, item: &Type) -> Option<String> {
        let world = self.world;
        let plain = |kind: &str| Some(format!("{kind}, &\"\", null"));
        match item {
            Type::Bool => plain("TYPE_BOOL"),
            Type::Int | Type::Enum(_) | Type::Value("state") => plain("TYPE_INT"),
            Type::Float => plain("TYPE_FLOAT"),
            Type::Text => plain("TYPE_STRING"),
            Type::List(_) => plain("TYPE_ARRAY"),
            Type::Dictionary(_) => plain("TYPE_DICTIONARY"),
            Type::Function(_) => plain("TYPE_CALLABLE"),
            Type::Signal(_) => plain("TYPE_SIGNAL"),
            Type::Value(name) => {
                // Vector2i is TYPE_VECTOR2I, PackedByteArray is TYPE_PACKED_BYTE_ARRAY.
                let mut kind = String::new();
                let mut before = ' ';
                for c in name.chars() {
                    if c.is_ascii_uppercase() && before.is_ascii_lowercase() || (c == 'A' && before.is_ascii_digit()) {
                        kind.push('_');
                    }
                    kind.push(c.to_ascii_uppercase());
                    before = c;
                }
                plain(&format!("TYPE_{kind}"))
            }
            Type::Class(id) => {
                if world.script(*id).is_some_and(|c| c.is_interface) {
                    return Some("TYPE_OBJECT, &\"Object\", null".into());
                }
                let godot = world.parent_godot_class(*id).map_or("Object", |g| world.class_name(g));
                let script = if world.script(*id).is_some() { self.class_ref(*id) } else { "null".into() };
                Some(format!("TYPE_OBJECT, &\"{godot}\", {script}"))
            }
            Type::Nullable(inner) if inner.class().is_some() => self.item_kind(inner),
            _ => None,
        }
    }

    /// Makes a plain list into one of the right type.
    pub(super) fn typed_list(&mut self, list: &str, item: &Type) -> String {
        match self.item_kind(item) {
            Some(kind) => format!("Array({list}, {kind})"),
            None => list.to_string(),
        }
    }

    pub(super) fn typed_dictionary(&mut self, dictionary: &str, pair: &(Type, Type)) -> String {
        let (key, value) = (self.item_kind(&pair.0), self.item_kind(&pair.1));
        if key.is_none() && value.is_none() {
            return dictionary.to_string();
        }
        let or_any = |kind: Option<String>| kind.unwrap_or_else(|| "TYPE_NIL, &\"\", null".into());
        format!("Dictionary({dictionary}, {}, {})", or_any(key), or_any(value))
    }

    pub(super) fn local_name(&self, local: &Local) -> String {
        if CALLED.contains(&local.name.as_str()) { format!("{}_", local.name) } else { word(&local.name) }
    }

    /// The name of a member in the code: Godot's callbacks have an underscore, and what is in a state its name.
    pub(super) fn member_name(&self, member: &Member, state: Option<&str>) -> String {
        let name = match &member.kind {
            MemberKind::Function(f) => f.callback.clone().unwrap_or_else(|| member.name.clone()),
            _ => member.name.clone(),
        };
        match state {
            Some(state) => format!("__{state}_{name}"),
            None => word(&name),
        }
    }

    /// The text for a type's starting value, as Ember promises it.
    pub(super) fn start_value(&mut self, ty: &Type) -> String {
        match ty {
            Type::Bool => "false".into(),
            Type::Int | Type::Value("state") => "0".into(),
            Type::Float => "0.0".into(),
            Type::Text => "\"\"".into(),
            Type::Enum(id) => {
                let e = self.world.enumeration(*id);
                let first = e.values.first().cloned().unwrap_or_default();
                if e.is_godot { "0".into() } else { format!("{}.{}", self.enum_ref(*id), word(&first)) }
            }
            Type::Value(name) => format!("{name}()"),
            Type::List(_) => "[]".into(),
            Type::Dictionary(_) => "{}".into(),
            _ => "null".into(),
        }
    }
}
