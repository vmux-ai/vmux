use std::collections::{HashMap, HashSet};

use dioxus_core::ElementId;

use crate::tui::elements::{NodeKind, NodeSpec};
use crate::tui::style::TuiStyle;
use crate::tui::theme::Palette;

#[derive(Clone, Debug)]
pub struct TuiDomNode {
    pub id: ElementId,
    pub spec: NodeSpec,
    pub parent: Option<ElementId>,
    pub children: Vec<ElementId>,
    pub listeners: HashSet<&'static str>,
    pub scroll_override: Option<(u16, u16)>,
    pub caret_override: Option<usize>,
    pub placeholder: bool,
}

impl TuiDomNode {
    pub(super) fn root() -> Self {
        Self {
            id: ElementId(0),
            spec: NodeSpec {
                kind: NodeKind::Box,
                id: None,
                focusable: false,
                style: TuiStyle {
                    width: vmux_flex::Val::Percent(100.0),
                    height: vmux_flex::Val::Percent(100.0),
                    ..TuiStyle::default()
                },
            },
            parent: None,
            children: Vec::new(),
            listeners: HashSet::new(),
            scroll_override: None,
            caret_override: None,
            placeholder: false,
        }
    }

    pub(super) fn placeholder(id: ElementId) -> Self {
        Self {
            id,
            spec: NodeSpec {
                kind: NodeKind::Box,
                id: None,
                focusable: false,
                style: TuiStyle {
                    display: vmux_flex::Display::None,
                    ..TuiStyle::default()
                },
            },
            parent: None,
            children: Vec::new(),
            listeners: HashSet::new(),
            scroll_override: None,
            caret_override: None,
            placeholder: true,
        }
    }

    pub(super) fn text(id: ElementId, text: String) -> Self {
        Self {
            id,
            spec: NodeSpec {
                kind: NodeKind::Text(text),
                id: None,
                focusable: false,
                style: TuiStyle::default(),
            },
            parent: None,
            children: Vec::new(),
            listeners: HashSet::new(),
            scroll_override: None,
            caret_override: None,
            placeholder: false,
        }
    }

    pub(super) fn element(id: ElementId) -> Self {
        Self {
            id,
            spec: NodeSpec {
                kind: NodeKind::Box,
                id: None,
                focusable: false,
                style: TuiStyle::default(),
            },
            parent: None,
            children: Vec::new(),
            listeners: HashSet::new(),
            scroll_override: None,
            caret_override: None,
            placeholder: false,
        }
    }
}

pub struct TuiDomTree {
    pub(super) nodes: HashMap<ElementId, TuiDomNode>,
    pub(super) stack: Vec<ElementId>,
    pub(super) next_anonymous: usize,
    pub(super) dirty: bool,
    pub(super) palette: Palette,
}

pub(crate) struct TuiDomTreeMut<'a>(pub(crate) &'a mut TuiDomTree);

impl Default for TuiDomTree {
    fn default() -> Self {
        Self::from(Palette::default())
    }
}

impl From<Palette> for TuiDomTree {
    fn from(palette: Palette) -> Self {
        let mut nodes = HashMap::new();
        nodes.insert(ElementId(0), TuiDomNode::root());
        Self {
            nodes,
            stack: Vec::new(),
            next_anonymous: usize::MAX / 2,
            dirty: true,
            palette,
        }
    }
}

impl TuiDomTree {
    pub fn node(&self, id: ElementId) -> Option<&TuiDomNode> {
        self.nodes.get(&id)
    }

    pub fn all_nodes(&self) -> &HashMap<ElementId, TuiDomNode> {
        &self.nodes
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn find_by_string_id(&self, id: &str) -> Option<ElementId> {
        self.nodes
            .values()
            .find(|node| node.spec.id.as_deref() == Some(id))
            .map(|node| node.id)
    }

    pub fn has_animation(&self) -> bool {
        self.nodes
            .values()
            .any(|node| matches!(node.spec.kind, NodeKind::MatrixRain { .. }))
    }

    pub fn is_descendant(&self, candidate: ElementId, ancestor: ElementId) -> bool {
        let mut cursor = Some(candidate);
        while let Some(current) = cursor {
            if current == ancestor {
                return true;
            }
            cursor = self.nodes.get(&current).and_then(|n| n.parent);
        }
        false
    }

    pub fn listener_target_within(
        &self,
        mut cursor: Option<ElementId>,
        boundary: Option<ElementId>,
        event_name: &'static str,
    ) -> Option<ElementId> {
        while let Some(current) = cursor {
            let node = self.nodes.get(&current)?;
            if node.listeners.contains(event_name) {
                return Some(current);
            }
            if boundary == Some(current) {
                return None;
            }
            cursor = node.parent;
        }
        None
    }

    pub fn first_listener(&self, event_name: &'static str) -> Option<ElementId> {
        self.nodes
            .values()
            .filter(|n| n.listeners.contains(event_name))
            .max_by_key(|n| n.spec.style.z_index)
            .map(|n| n.id)
    }

    pub fn topmost_modal(&self) -> Option<ElementId> {
        let mut best: Option<(i32, ElementId)> = None;
        let mut stack = vec![(ElementId(0), 0i32)];
        while let Some((id, base_z)) = stack.pop() {
            let Some(node) = self.node(id) else {
                continue;
            };
            if node.placeholder || node.spec.style.display == vmux_flex::Display::None {
                continue;
            }
            let z = base_z.saturating_add(node.spec.style.z_index);
            if matches!(node.spec.kind, NodeKind::Modal { .. })
                && best.is_none_or(|(best_z, _)| z >= best_z)
            {
                best = Some((z, id));
            }
            let mut ordered: Vec<(i32, ElementId)> = node
                .children
                .iter()
                .filter_map(|&child_id| {
                    let child = self.node(child_id)?;
                    Some((child.spec.style.z_index, child_id))
                })
                .collect();
            ordered.sort_by_key(|&(child_z, _)| child_z);
            for (_, child_id) in ordered.into_iter().rev() {
                stack.push((child_id, z));
            }
        }
        best.map(|(_, id)| id)
    }

    pub(super) fn resolve_path(&self, root: ElementId, path: &[u8]) -> Option<ElementId> {
        let mut current = root;
        for &index in path {
            let node = self.nodes.get(&current)?;
            current = *node.children.get(usize::from(index))?;
        }
        Some(current)
    }
}

impl<'a> TuiDomTreeMut<'a> {
    pub fn node_mut(self, id: ElementId) -> Option<&'a mut TuiDomNode> {
        self.0.nodes.get_mut(&id)
    }

    pub fn clear_dirty(self) {
        self.0.dirty = false;
    }

    pub fn mark_dirty(self) {
        self.0.dirty = true;
    }

    pub(super) fn detach(self, id: ElementId) {
        let parent = self.0.nodes.get(&id).and_then(|node| node.parent);
        if let Some(parent_id) = parent
            && let Some(parent_node) = self.0.nodes.get_mut(&parent_id)
        {
            parent_node.children.retain(|child| *child != id);
        }
        if let Some(node) = self.0.nodes.get_mut(&id) {
            node.parent = None;
        }
    }

    pub(super) fn remove_subtree(self, id: ElementId) {
        TuiDomTreeMut(&mut *self.0).detach(id);
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            if let Some(node) = self.0.nodes.remove(&current) {
                stack.extend(node.children);
            }
        }
    }

    pub(super) fn replace_node(self, target: ElementId, replacement: Vec<ElementId>) {
        let Some(parent_id) = self.0.nodes.get(&target).and_then(|node| node.parent) else {
            return;
        };
        for &child in &replacement {
            TuiDomTreeMut(&mut *self.0).detach(child);
            if let Some(node) = self.0.nodes.get_mut(&child) {
                node.parent = Some(parent_id);
            }
        }
        if let Some(parent) = self.0.nodes.get_mut(&parent_id)
            && let Some(pos) = parent.children.iter().position(|child| *child == target)
        {
            parent.children.splice(pos..=pos, replacement);
        }
        if let Some(node) = self.0.nodes.get_mut(&target) {
            node.parent = None;
        }
        TuiDomTreeMut(self.0).remove_subtree(target);
    }
}
