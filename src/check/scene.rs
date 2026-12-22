//! Checks scenes against the scripts they use: empty `[Export]` fields.

use super::Checker;
use super::world::{Field, MemberKind};
use crate::project::scene::Node;
use crate::source::{Problem, Span};
use crate::types::{ClassId, Type};

impl Checker<'_, '_> {
    pub(super) fn check_scenes(&mut self) {
        let world = self.world;
        for (path, scene) in &world.project.scenes {
            let short = path.rsplit('/').next().unwrap_or(path);
            for node in &scene.nodes {
                let Some(class) = node.script.as_ref().and_then(|s| world.by_path.get(s)) else { continue };
                for (owner, field, name) in self.must_be_filled(*class) {
                    debug_assert!(field.is_export);
                    if is_filled(node, &name) {
                        continue;
                    }
                    let Some(found) = world.script(owner) else { continue };
                    let Some(member) = found.members.get(&name) else { continue };
                    let message = format!("{short}: {} has no {name}", world.class_name(*class));
                    self.empty_field(path, node, &name, (found.file, member.span), message);
                }
            }
        }
    }

    fn empty_field(&mut self, scene: &str, node: &Node, field: &str, (file, span): (usize, Span), message: String) {
        const NAME: &str = "empty_when_created";
        let copies = self.copies(scene, node, field);
        // For what code creates, only the code knows whether it fills the field: that can't be an error.
        let (is_root, can_be_right) = (node.path.is_empty(), copies != Copies::SomeEmpty);
        if let Some((_, file, span)) = self.loaded_scenes.iter().find(|(path, ..)| path == scene).filter(|_| is_root && can_be_right) {
            self.problems.add(*file, Problem::warning(*span, NAME, message));
        } else if copies == Copies::None && is_root && self.world.project.scenes.values().any(|s| s.holds.iter().any(|h| h == scene)) {
            self.problems.add(file, Problem::warning(span, NAME, message));
        } else if copies != Copies::AllFilled {
            self.problems.add(file, Problem::error(span, message));
        }
    }

    /// The exported fields that start empty and can't stay so.
    fn must_be_filled(&self, class: ClassId) -> Vec<(ClassId, Field, String)> {
        let mut out = Vec::new();
        for owner in self.world.line(class) {
            for member in self.world.written_members(owner, None) {
                let crate::ast::MemberKind::Field(written) = &member.kind else { continue };
                let found = self.world.script(owner).and_then(|c| c.members.get(&written.name.text));
                let Some(MemberKind::Field(field)) = found.map(|m| &m.kind) else { continue };
                if field.is_export && written.value.is_none() && matches!(field.ty, Type::Class(_)) {
                    out.push((owner, field.clone(), written.name.text.clone()));
                }
            }
        }
        out
    }

    /// The root of a scene may leave a field empty when every scene that has a copy of it fills it.
    fn copies(&self, scene: &str, node: &Node, field: &str) -> Copies {
        if !node.path.is_empty() {
            return Copies::None;
        }
        let all = self.world.project.scenes.values().flat_map(|s| &s.nodes).filter(|n| n.scene.as_deref() == Some(scene));
        let filled: Vec<bool> = all.map(|n| is_filled(n, field)).collect();
        match filled[..] {
            [] => Copies::None,
            _ if filled.contains(&false) => Copies::SomeEmpty,
            _ => Copies::AllFilled,
        }
    }
}

/// What the scenes that have a copy of a scene do with one of its empty fields.
#[derive(PartialEq)]
enum Copies {
    None,
    SomeEmpty,
    AllFilled,
}

fn is_filled(node: &Node, field: &str) -> bool {
    node.properties.iter().any(|(name, value)| name == field && value != "null")
}
