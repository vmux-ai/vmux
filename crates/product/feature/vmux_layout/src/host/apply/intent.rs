use std::collections::{HashMap, HashSet};

use bevy::prelude::Entity;
use vmux_ecs::OperationTargetRevision;

use crate::protocol::{Focus, LayoutNode, NodeKind};

use super::{Reconcile, current::CurrentLayout};

struct LayoutNodeContains<'a>(&'a LayoutNode);

impl LayoutNodeContains<'_> {
    fn matches(&self, target: &str, stack: Option<&str>) -> bool {
        match self.0 {
            LayoutNode::Split { children, .. } => children
                .iter()
                .any(|child| Self(child).matches(target, stack)),
            LayoutNode::Pane { id, stacks, .. } => {
                if id.as_deref() == Some(target) {
                    return stack
                        .is_none_or(|id| stacks.iter().any(|item| item.id.as_deref() == Some(id)));
                }
                stack.is_none() && stacks.iter().any(|item| item.id.as_deref() == Some(target))
            }
        }
    }
}

struct LayoutNodeValidator<'a>(&'a LayoutNode);

impl LayoutNodeValidator<'_> {
    fn validate(&self, seen: &mut HashSet<Entity>) -> Result<usize, String> {
        match self.0 {
            LayoutNode::Split {
                id,
                flex_weights,
                children,
                ..
            } => {
                NodeValidator(seen).validate_id(id.as_deref(), NodeKind::Split)?;
                if id.is_none() && children.is_empty() {
                    return Err("update_layout: Split must have at least one child".into());
                }
                if !flex_weights.is_empty() && flex_weights.len() != children.len() {
                    return Err("update_layout: FlexWeightsLengthMismatch".into());
                }
                if flex_weights
                    .iter()
                    .any(|weight| !weight.is_finite() || *weight <= 0.0)
                {
                    return Err("update_layout: invalid flex weight".into());
                }
                let mut zoomed = 0;
                for child in children {
                    zoomed += Self(child).validate(seen)?;
                }
                Ok(zoomed)
            }
            LayoutNode::Pane {
                id,
                stacks,
                is_zoomed,
            } => {
                NodeValidator(seen).validate_id(id.as_deref(), NodeKind::Pane)?;
                if id.is_none() && stacks.is_empty() {
                    return Err("update_layout: NewPaneMissingStacks".into());
                }
                for stack in stacks {
                    NodeValidator(seen).validate_id(stack.id.as_deref(), NodeKind::Stack)?;
                    if stack.id.is_none() && stack.url.is_empty() {
                        return Err("update_layout: NewStackMissingUrl".into());
                    }
                    if stack.id.is_none() && stack.kind.is_empty() {
                        return Err("update_layout: NewStackMissingKind".into());
                    }
                }
                Ok(usize::from(*is_zoomed))
            }
        }
    }
}

pub(super) struct ReconcileOps<'a>(pub(super) &'a Reconcile);

impl ReconcileOps<'_> {
    pub(super) fn validate(&self) -> Result<HashSet<Entity>, String> {
        if self.0.snapshot.tabs.is_empty() {
            return Err("update_layout: snapshot must contain at least one tab".into());
        }
        let mut seen = HashSet::new();
        let mut active = 0;
        for tab in &self.0.snapshot.tabs {
            NodeValidator(&mut seen).validate_id(tab.id.as_deref(), NodeKind::Tab)?;
            if tab.id.is_none() && tab.name.is_empty() {
                return Err("update_layout: NewTabMissingName".into());
            }
            active += usize::from(tab.is_active);
            let zoomed = LayoutNodeValidator(&tab.root).validate(&mut seen)?;
            if zoomed > 1 {
                return Err("update_layout: multiple zoomed panes in one tab".into());
            }
        }
        if active > 1 {
            return Err("update_layout: multiple active tabs".into());
        }
        self.validate_focus(&self.0.snapshot.focused, &seen)?;
        Ok(seen)
    }

    fn validate_focus(&self, focus: &Focus, seen: &HashSet<Entity>) -> Result<(), String> {
        for (id, expected) in [
            (focus.tab.as_deref(), NodeKind::Tab),
            (focus.pane.as_deref(), NodeKind::Pane),
            (focus.stack.as_deref(), NodeKind::Stack),
        ] {
            if let Some(id) = id {
                let (kind, entity) = NodeIdParser(id).parse()?;
                if kind != expected || !seen.contains(&entity) {
                    return Err(format!("update_layout: FocusReferencesUnknownId {id}"));
                }
            }
        }
        for tab in &self.0.snapshot.tabs {
            if let Some(tab_id) = focus.tab.as_deref()
                && tab.id.as_deref() != Some(tab_id)
            {
                continue;
            }
            if let Some(pane) = focus.pane.as_deref() {
                if !LayoutNodeContains(&tab.root).matches(pane, focus.stack.as_deref()) {
                    continue;
                }
            } else if let Some(stack) = focus.stack.as_deref()
                && !LayoutNodeContains(&tab.root).matches(stack, None)
            {
                continue;
            }
            return Ok(());
        }
        if focus.tab.is_none() && focus.pane.is_none() && focus.stack.is_none() {
            return Ok(());
        }
        Err("update_layout: inconsistent focus ancestry".into())
    }
}

struct NodeValidator<'a>(&'a mut HashSet<Entity>);

impl NodeValidator<'_> {
    fn validate_id(&mut self, id: Option<&str>, expected: NodeKind) -> Result<(), String> {
        let Some(id) = id else {
            return Ok(());
        };
        let (kind, entity) = NodeIdParser(id).parse()?;
        if kind != expected {
            return Err(format!("update_layout: WrongKindForPosition {id}"));
        }
        if !self.0.insert(entity) {
            return Err(format!("update_layout: DuplicateId {id}"));
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) struct NodeIdParser<'a>(pub(super) &'a str);

impl NodeIdParser<'_> {
    pub(super) fn parse(self) -> Result<(NodeKind, Entity), String> {
        let (kind, bits) = NodeKind::parse_id(self.0)
            .map_err(|_| format!("update_layout: InvalidIdFormat {}", self.0))?;
        let entity = Entity::try_from_bits(bits)
            .ok_or_else(|| format!("update_layout: InvalidIdFormat {}", self.0))?;
        Ok((kind, entity))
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
        let mut retained = ReconcileOps(intent).validate()?;
        let current = self.entities(scope);
        for &entity in &retained {
            if !current.contains(&entity) || self.retiring(entity) {
                return Err(format!("update_layout: MissingReferencedEntity {entity:?}"));
            }
        }
        let mut roots = HashMap::new();
        for tab in &intent.snapshot.tabs {
            if matches!(tab.root, LayoutNode::Split { id: None, .. })
                && let Some(id) = tab.id.as_deref()
            {
                let tab = NodeIdParser(id).parse()?.1;
                if let Some(root) = self.root_split(tab)
                    && retained.insert(root)
                {
                    roots.insert(tab, root);
                }
            }
        }
        for &entity in &current {
            if !retained.contains(&entity)
                && (self.retiring(entity)
                    || self.is_stack(entity) && (self.protected(entity) || self.uncaptured(entity)))
            {
                return Err(
                    "update_layout: close requires confirmation or presentation drain".into(),
                );
            }
        }
        for tab in &intent.snapshot.tabs {
            self.check_kind(tab.id.as_deref(), NodeKind::Tab)?;
            self.check_node(&tab.root)?;
        }
        Ok((retained, roots))
    }

    fn check_kind(&self, id: Option<&str>, expected: NodeKind) -> Result<(), String> {
        if let Some(id) = id {
            let (_, entity) = NodeIdParser(id).parse()?;
            if !self.matches(entity, expected) {
                return Err(format!("update_layout: WrongKindForPosition {id}"));
            }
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
