//! Checks scenes against the scripts they use: empty `[Export]` fields.

use super::Checker;
use super::world::{Field, MemberKind};
use crate::project::scene::Node;
use crate::source::Problem;
use crate::types::{ClassId, Type};

impl Checker<'_, '_> {
    pub(super) fn check_scenes(&mut self) {
        let world = self.world;
        for (path, scene) in &world.project.scenes {
            let short = path.rsplit('/').next().unwrap_or(path);
            for node in &scene.nodes {
                let Some(class) = node.script.as_ref().and_then(|s| world.by_path.get(s)) else { continue };
                for (owner, field, name) in self.must_be_filled(*class) {
                    if is_filled(node, &name) || self.is_filled_outside(path, node, &name) {
                        continue;
                    }
                    let Some(member) = world.script(owner).and_then(|c| c.members.get(&name)) else { continue };
                    let file = world.script(owner).map_or(0, |c| c.file);
                    let message = format!("{short}: {} has no {name}", world.class_name(*class));
                    debug_assert!(field.is_export);
                    self.problems.add(file, Problem::error(member.span, message));
                }
            }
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
    fn is_filled_outside(&self, scene: &str, node: &Node, field: &str) -> bool {
        if !node.path.is_empty() {
            return false;
        }
        let copies = self.world.project.scenes.values().flat_map(|s| &s.nodes).filter(|n| n.scene.as_deref() == Some(scene));
        let filled: Vec<bool> = copies.map(|n| is_filled(n, field)).collect();
        !filled.is_empty() && filled.iter().all(|f| *f)
    }
}

fn is_filled(node: &Node, field: &str) -> bool {
    node.properties.iter().any(|(name, value)| name == field && value != "null")
}
