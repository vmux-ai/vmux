use std::collections::{HashMap, HashSet};

use bevy_ecs::prelude::Entity;
use vmux_ecs::OperationTargetRevision;

use crate::protocol::{LayoutNode, NodeKind};

use super::{Reconcile, current::CurrentLayout};

#[derive(Clone, Copy)]
struct LayoutNodeValidator(usize);

impl TryFrom<(&mut HashSet<Entity>, &LayoutNode)> for LayoutNodeValidator {
    type Error = String;

    fn try_from((seen, root): (&mut HashSet<Entity>, &LayoutNode)) -> Result<Self, Self::Error> {
        let mut validate_id = |id: Option<&str>, expected: NodeKind| -> Result<(), String> {
            let Some(id) = id else { return Ok(()) };
            let (kind, entity) = <(NodeKind, Entity)>::try_from(NodeIdParser(id))?;
            if kind != expected {
                return Err(format!("update_layout: WrongKindForPosition {id}"));
            }
            if !seen.insert(entity) {
                return Err(format!("update_layout: DuplicateId {id}"));
            }
            Ok(())
        };
        let mut zoomed = 0;
        let mut nodes = vec![root];
        while let Some(node) = nodes.pop() {
            match node {
                LayoutNode::Split {
                    id,
                    flex_weights,
                    children,
                    ..
                } => {
                    validate_id(id.as_deref(), NodeKind::Split)?;
                    if id.is_none() && children.is_empty() {
                        return Err("update_layout: Split must have at least one child".into());
                    }
                    if !flex_weights.is_empty() && flex_weights.len() != children.len() {
                        return Err("update_layout: FlexWeightsLengthMismatch".into());
                    }
                    if flex_weights.iter().any(|w| !w.is_finite() || *w <= 0.0) {
                        return Err("update_layout: invalid flex weight".into());
                    }
                    nodes.extend(children.iter().rev());
                }
                LayoutNode::Pane {
                    id,
                    stacks,
                    is_zoomed,
                } => {
                    validate_id(id.as_deref(), NodeKind::Pane)?;
                    if id.is_none() && stacks.is_empty() {
                        return Err("update_layout: NewPaneMissingStacks".into());
                    }
                    for stack in stacks {
                        validate_id(stack.id.as_deref(), NodeKind::Stack)?;
                        if stack.id.is_none() && stack.url.is_empty() {
                            return Err("update_layout: NewStackMissingUrl".into());
                        }
                        if stack.id.is_none() && stack.kind.is_empty() {
                            return Err("update_layout: NewStackMissingKind".into());
                        }
                    }
                    zoomed += usize::from(*is_zoomed);
                }
            }
        }
        Ok(Self(zoomed))
    }
}

pub(super) struct NodeValidator<'a>(pub(super) &'a mut HashSet<Entity>);

impl<'a> TryFrom<(&'a mut HashSet<Entity>, &Reconcile)> for NodeValidator<'a> {
    type Error = String;

    fn try_from(
        (seen, reconcile): (&'a mut HashSet<Entity>, &Reconcile),
    ) -> Result<Self, Self::Error> {
        if reconcile.snapshot.tabs.is_empty() {
            return Err("update_layout: snapshot must contain at least one tab".into());
        }
        let mut active = 0;
        for tab in &reconcile.snapshot.tabs {
            if let Some(id) = tab.id.as_deref() {
                let (kind, entity) = <(NodeKind, Entity)>::try_from(NodeIdParser(id))?;
                if kind != NodeKind::Tab {
                    return Err(format!("update_layout: WrongKindForPosition {id}"));
                }
                if !seen.insert(entity) {
                    return Err(format!("update_layout: DuplicateId {id}"));
                }
            }
            if tab.id.is_none() && tab.name.is_empty() {
                return Err("update_layout: NewTabMissingName".into());
            }
            active += usize::from(tab.is_active);
            let zoomed = LayoutNodeValidator::try_from((&mut *seen, &tab.root))?.0;
            if zoomed > 1 {
                return Err("update_layout: multiple zoomed panes in one tab".into());
            }
        }
        if active > 1 {
            return Err("update_layout: multiple active tabs".into());
        }
        let focus = &reconcile.snapshot.focused;
        for (id, expected) in [
            (focus.tab.as_deref(), NodeKind::Tab),
            (focus.pane.as_deref(), NodeKind::Pane),
            (focus.stack.as_deref(), NodeKind::Stack),
        ] {
            if let Some(id) = id {
                let (kind, entity) = <(NodeKind, Entity)>::try_from(NodeIdParser(id))?;
                if kind != expected || !seen.contains(&entity) {
                    return Err(format!("update_layout: FocusReferencesUnknownId {id}"));
                }
            }
        }
        if focus.tab.is_none() && focus.pane.is_none() && focus.stack.is_none() {
            return Ok(Self(seen));
        }
        let target_and_stack = match (focus.pane.as_deref(), focus.stack.as_deref()) {
            (Some(pane), stack) => Some((pane, stack)),
            (None, Some(stack)) => Some((stack, None)),
            (None, None) => None,
        };
        for tab in &reconcile.snapshot.tabs {
            if let Some(tab_id) = focus.tab.as_deref()
                && tab.id.as_deref() != Some(tab_id)
            {
                continue;
            }
            let Some((target, stack)) = target_and_stack else {
                return Ok(Self(seen));
            };
            let mut nodes = vec![&tab.root];
            while let Some(node) = nodes.pop() {
                match node {
                    LayoutNode::Split { children, .. } => nodes.extend(children.iter()),
                    LayoutNode::Pane { id, stacks, .. }
                        if id.as_deref() == Some(target)
                            && stack.is_none_or(|s| {
                                stacks.iter().any(|item| item.id.as_deref() == Some(s))
                            })
                            || stack.is_none()
                                && stacks.iter().any(|item| item.id.as_deref() == Some(target)) =>
                    {
                        return Ok(Self(seen));
                    }
                    LayoutNode::Pane { .. } => {}
                }
            }
        }
        Err("update_layout: inconsistent focus ancestry".into())
    }
}

#[derive(Clone, Copy)]
pub(super) struct NodeIdParser<'a>(pub(super) &'a str);

impl TryFrom<NodeIdParser<'_>> for (NodeKind, Entity) {
    type Error = String;

    fn try_from(parser: NodeIdParser<'_>) -> Result<Self, Self::Error> {
        let (kind, bits) = NodeKind::parse_id(parser.0)
            .map_err(|_| format!("update_layout: InvalidIdFormat {}", parser.0))?;
        let entity = Entity::try_from_bits(bits)
            .ok_or_else(|| format!("update_layout: InvalidIdFormat {}", parser.0))?;
        Ok((kind, entity))
    }
}

impl TryFrom<NodeIdParser<'_>> for Entity {
    type Error = String;

    fn try_from(parser: NodeIdParser<'_>) -> Result<Self, Self::Error> {
        Ok(<(NodeKind, Entity)>::try_from(parser)?.1)
    }
}

impl CurrentLayout<'_, '_> {
    pub(super) fn preflight(
        &self,
        intent: &Reconcile,
        scope: Option<Entity>,
        revision: OperationTargetRevision,
    ) -> Result<(HashSet<Entity>, HashMap<Entity, Entity>), String> {
        if self.scope()? != scope
            || !vmux_ecs::OperationTargetRevisionOps(revision).accepts(Some(self.revision(scope)))
        {
            return Err("update_layout: layout revision or scope changed".into());
        }
        let mut retained = HashSet::new();
        let validated = NodeValidator::try_from((&mut retained, intent))?;
        let current = self.entities(scope);
        for &entity in validated.0.iter() {
            if !current.contains(&entity) || self.retiring(entity) {
                return Err(format!("update_layout: MissingReferencedEntity {entity:?}"));
            }
        }
        let mut roots = HashMap::new();
        for tab in &intent.snapshot.tabs {
            self.check_kind(tab.id.as_deref(), NodeKind::Tab)?;
            self.check_node(&tab.root)?;
            if matches!(tab.root, LayoutNode::Split { id: None, .. })
                && let Some(id) = tab.id.as_deref()
            {
                let tab = Entity::try_from(NodeIdParser(id))?;
                if let Some(root) = self.root_split(tab).filter(|root| retained.insert(*root)) {
                    roots.insert(tab, root);
                }
            }
        }
        let close_err = "update_layout: close requires confirmation or presentation drain";
        for &entity in &current {
            let blocked = self.retiring(entity)
                || self.is_stack(entity) && (self.protected(entity) || self.uncaptured(entity));
            if !retained.contains(&entity) && blocked {
                return Err(close_err.into());
            }
        }
        Ok((retained, roots))
    }

    fn check_kind(&self, id: Option<&str>, expected: NodeKind) -> Result<(), String> {
        let Some(id) = id else { return Ok(()) };
        if !self.matches(Entity::try_from(NodeIdParser(id))?, expected) {
            return Err(format!("update_layout: WrongKindForPosition {id}"));
        }
        Ok(())
    }

    fn check_node(&self, node: &LayoutNode) -> Result<(), String> {
        match node {
            LayoutNode::Split { id, children, .. } => {
                self.check_kind(id.as_deref(), NodeKind::Split)?;
                for child in children {
                    self.check_node(child)?;
                }
            }
            LayoutNode::Pane { id, stacks, .. } => {
                self.check_kind(id.as_deref(), NodeKind::Pane)?;
                for stack in stacks {
                    self.check_kind(stack.id.as_deref(), NodeKind::Stack)?;
                }
            }
        }
        Ok(())
    }
}
