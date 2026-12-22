//! Faint hints: not mistakes, only what could be tidier.

use super::View;
use super::names::Thing;
use crate::ast::Access;
use crate::check::world::{Language, MemberKind};
use crate::lexer::{self, Kind};
use crate::source::Span;
use crate::types::ClassId;
use std::collections::{HashMap, HashSet};

/// Where a member is used.
#[derive(Clone, Copy, Default)]
struct Uses {
    in_class: bool,
    elsewhere: bool,
}

impl View<'_, '_> {
    /// Every text, and every name in GDScript that could be of anything.
    fn unsure_words(&self) -> HashSet<String> {
        let texts = self.world().project.sources.iter().flat_map(|s| lexer::lex(&s.text).tokens).filter_map(|t| match t.kind {
            Kind::Text(text) => Some(text),
            _ => None,
        });
        texts.chain(self.others().values().flat_map(|o| o.unsure.iter().map(|(_, word)| word.clone()))).collect()
    }

    /// What is public in these files, but only used by its own class.
    pub fn could_be_private(&self, files: &[usize]) -> Vec<(usize, Span, String)> {
        let world = self.world();
        let mut uses: HashMap<(ClassId, &str), Uses> = HashMap::new();
        let spans: HashMap<ClassId, (&str, Span)> = world
            .scripts()
            .filter(|(_, c)| c.language == Language::Ember && files.contains(&c.file))
            .filter_map(|(id, c)| Some((id, (c.path.as_str(), world.written(id)?.span))))
            .collect();
        for (path, named) in self.all_names().filter(|(_, n)| !n.is_definition) {
            let Thing::Member { owner, name, .. } = &named.thing else { continue };
            let Some((own_path, own)) = spans.get(owner) else { continue };
            let is_inside = *own_path == path && own.start <= named.span.start && named.span.end <= own.end;
            let found = uses.entry((*owner, name)).or_default();
            found.in_class |= is_inside;
            found.elsewhere |= !is_inside;
        }
        let unsure = self.unsure_words();
        let mut out = Vec::new();
        for id in spans.keys() {
            let Some(class) = world.script(*id).filter(|c| !c.is_interface) else { continue };
            for written in world.written_members(*id, None) {
                let Some(member) = super::hover::written_name(written).and_then(|n| class.members.get(&n.text)) else { continue };
                let is_plain = match &member.kind {
                    MemberKind::Field(field) => !field.is_export,
                    MemberKind::Function(function) => function.callback.is_none() && !function.is_abstract,
                    MemberKind::Constant(_) => true,
                    MemberKind::Signal(_) | MemberKind::Enum(_) => false,
                };
                let thing = Thing::Member { owner: *id, state: None, name: member.name.clone() };
                let used = uses.get(&(*id, member.name.as_str())).copied().unwrap_or_default();
                let is_free = is_plain && member.access == Access::Public && written.tags.is_empty() && used.in_class && !used.elsewhere;
                if is_free && self.family(&thing).len() == 1 && !unsure.contains(member.name.as_str()) {
                    out.push((class.file, member.span, format!("only this class uses {}: it could be private", member.name)));
                }
            }
        }
        out.sort_by_key(|(file, span, _)| (*file, span.start));
        out
    }
}
