use std::collections::{HashMap, HashSet};

use dioxus_core::{
    AttributeValue, ElementId, Template, TemplateAttribute, TemplateNode, WriteMutations,
};

use crate::elements::{NODE_SPEC_ATTR, NodeKind, NodeSpec};
use crate::style::TuiStyle;

type DomNodeId = ElementId;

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
    fn root() -> Self {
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

    fn placeholder(id: ElementId) -> Self {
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

    fn text(id: ElementId, text: String) -> Self {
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

    fn element(id: ElementId) -> Self {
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
    nodes: HashMap<ElementId, TuiDomNode>,
    stack: Vec<ElementId>,
    next_anonymous: usize,
    dirty: bool,
}

pub struct TuiDomTreeMut<'a>(pub &'a mut TuiDomTree);

impl Default for TuiDomTree {
    fn default() -> Self {
        let mut nodes = HashMap::new();
        nodes.insert(ElementId(0), TuiDomNode::root());
        Self {
            nodes,
            stack: Vec::new(),
            next_anonymous: usize::MAX / 2,
            dirty: true,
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

    pub fn topmost_modal(&self) -> Option<ElementId> {
        let mut best: Option<(i32, ElementId)> = None;
        let mut stack = vec![(ElementId(0), 0i32)];
        while let Some((id, base_z)) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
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
                    let child = self.nodes.get(&child_id)?;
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

    pub fn active_text_input(
        &self,
        focused: Option<ElementId>,
        modal: Option<ElementId>,
    ) -> Option<ElementId> {
        let in_scope = |id: ElementId| modal.is_none_or(|m| self.is_descendant(id, m));
        if let Some(id) = focused
            && in_scope(id)
            && self
                .nodes
                .get(&id)
                .is_some_and(|node| matches!(node.spec.kind, NodeKind::TextInput { .. }))
        {
            return Some(id);
        }
        self.nodes
            .values()
            .find(|node| {
                matches!(node.spec.kind, NodeKind::TextInput { focused: true, .. })
                    && in_scope(node.id)
            })
            .map(|node| node.id)
    }

    pub fn first_listener_within(&self, root: ElementId, event_name: &str) -> Option<ElementId> {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if node.placeholder || node.spec.style.display == vmux_flex::Display::None {
                continue;
            }
            if node.listeners.contains(event_name) {
                return Some(id);
            }
            for &child in node.children.iter().rev() {
                stack.push(child);
            }
        }
        None
    }

    pub fn focusable_ancestor(
        &self,
        start: ElementId,
        boundary: Option<ElementId>,
    ) -> Option<ElementId> {
        let mut cursor = Some(start);
        while let Some(id) = cursor {
            if let Some(node) = self.nodes.get(&id) {
                if node.spec.focusable {
                    return Some(id);
                }
                if boundary == Some(id) {
                    return None;
                }
                cursor = node.parent;
            } else {
                return None;
            }
        }
        None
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

    fn resolve_path(&self, root: ElementId, path: &[u8]) -> Option<ElementId> {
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

    fn alloc_temp_id(self) -> DomNodeId {
        let id = ElementId(self.0.next_anonymous);
        self.0.next_anonymous = self.0.next_anonymous.wrapping_add(1);
        id
    }

    fn build_template_node(
        self,
        template_node: &TemplateNode,
        assigned_id: Option<DomNodeId>,
    ) -> DomNodeId {
        let id = assigned_id.unwrap_or_else(|| TuiDomTreeMut(&mut *self.0).alloc_temp_id());
        let mut node = match template_node {
            TemplateNode::Element { attrs, .. } => {
                let mut element = TuiDomNode::element(id);
                for attr in *attrs {
                    if let TemplateAttribute::Static { name, value, .. } = attr
                        && *name == "id"
                    {
                        element.spec.id = Some((*value).to_string());
                    }
                }
                element
            }
            TemplateNode::Text { text } => TuiDomNode::text(id, (*text).to_string()),
            TemplateNode::Dynamic { .. } => TuiDomNode::placeholder(id),
        };
        let mut child_ids = Vec::new();
        if let TemplateNode::Element { children, .. } = template_node {
            for child in *children {
                let child_id = TuiDomTreeMut(&mut *self.0).build_template_node(child, None);
                if let Some(child_node) = self.0.nodes.get_mut(&child_id) {
                    child_node.parent = Some(id);
                }
                child_ids.push(child_id);
            }
        }
        node.children = child_ids;
        self.0.nodes.insert(id, node);
        id
    }

    fn rebind_id(self, old: ElementId, new: ElementId) {
        if old == new {
            return;
        }
        let Some(mut node) = self.0.nodes.remove(&old) else {
            return;
        };
        node.id = new;
        let parent = node.parent;
        let children = node.children.clone();
        self.0.nodes.insert(new, node);
        if let Some(parent_id) = parent
            && let Some(parent_node) = self.0.nodes.get_mut(&parent_id)
        {
            for slot in &mut parent_node.children {
                if *slot == old {
                    *slot = new;
                }
            }
        }
        for child_id in children {
            if let Some(child) = self.0.nodes.get_mut(&child_id) {
                child.parent = Some(new);
            }
        }
        for slot in &mut self.0.stack {
            if *slot == old {
                *slot = new;
            }
        }
    }

    fn pop_nodes(self, count: usize) -> Vec<ElementId> {
        let start = self.0.stack.len().saturating_sub(count);
        self.0.stack.split_off(start)
    }

    fn detach(self, id: ElementId) {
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

    fn remove_subtree(self, id: ElementId) {
        TuiDomTreeMut(&mut *self.0).detach(id);
        let Some(node) = self.0.nodes.remove(&id) else {
            return;
        };
        for child in node.children {
            TuiDomTreeMut(&mut *self.0).remove_subtree(child);
        }
    }

    fn replace_node(self, target: ElementId, replacement: Vec<ElementId>) {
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

impl WriteMutations for TuiDomTree {
    fn append_children(&mut self, id: ElementId, m: usize) {
        let added = TuiDomTreeMut(self).pop_nodes(m);
        for &child in &added {
            TuiDomTreeMut(self).detach(child);
            if let Some(node) = self.nodes.get_mut(&child) {
                node.parent = Some(id);
            }
        }
        if let Some(parent) = self.nodes.get_mut(&id) {
            parent.children.extend(added);
        }
        self.dirty = true;
    }

    fn assign_node_id(&mut self, path: &'static [u8], id: ElementId) {
        let Some(&top) = self.stack.last() else {
            return;
        };
        if let Some(target) = self.resolve_path(top, path) {
            TuiDomTreeMut(self).rebind_id(target, id);
        }
        self.dirty = true;
    }

    fn create_placeholder(&mut self, id: ElementId) {
        self.nodes.insert(id, TuiDomNode::placeholder(id));
        self.stack.push(id);
        self.dirty = true;
    }

    fn create_text_node(&mut self, value: &str, id: ElementId) {
        self.nodes
            .insert(id, TuiDomNode::text(id, value.to_string()));
        self.stack.push(id);
        self.dirty = true;
    }

    fn load_template(&mut self, template: Template, index: usize, id: ElementId) {
        let Some(root) = template.roots.get(index) else {
            self.create_placeholder(id);
            return;
        };
        let created = TuiDomTreeMut(self).build_template_node(root, Some(id));
        self.stack.push(created);
        self.dirty = true;
    }

    fn replace_node_with(&mut self, id: ElementId, m: usize) {
        let replacement = TuiDomTreeMut(self).pop_nodes(m);
        TuiDomTreeMut(self).replace_node(id, replacement);
        self.dirty = true;
    }

    fn replace_placeholder_with_nodes(&mut self, path: &'static [u8], m: usize) {
        let replacement = TuiDomTreeMut(self).pop_nodes(m);
        let Some(&top) = self.stack.last() else {
            return;
        };
        if let Some(target) = self.resolve_path(top, path) {
            TuiDomTreeMut(self).replace_node(target, replacement);
        }
        self.dirty = true;
    }

    fn insert_nodes_after(&mut self, id: ElementId, m: usize) {
        let inserted = TuiDomTreeMut(self).pop_nodes(m);
        let Some(parent_id) = self.nodes.get(&id).and_then(|node| node.parent) else {
            return;
        };
        for &child in &inserted {
            TuiDomTreeMut(self).detach(child);
            if let Some(node) = self.nodes.get_mut(&child) {
                node.parent = Some(parent_id);
            }
        }
        if let Some(parent) = self.nodes.get_mut(&parent_id)
            && let Some(pos) = parent.children.iter().position(|child| *child == id)
        {
            parent.children.splice((pos + 1)..(pos + 1), inserted);
        }
        self.dirty = true;
    }

    fn insert_nodes_before(&mut self, id: ElementId, m: usize) {
        let inserted = TuiDomTreeMut(self).pop_nodes(m);
        let Some(parent_id) = self.nodes.get(&id).and_then(|node| node.parent) else {
            return;
        };
        for &child in &inserted {
            TuiDomTreeMut(self).detach(child);
            if let Some(node) = self.nodes.get_mut(&child) {
                node.parent = Some(parent_id);
            }
        }
        if let Some(parent) = self.nodes.get_mut(&parent_id)
            && let Some(pos) = parent.children.iter().position(|child| *child == id)
        {
            parent.children.splice(pos..pos, inserted);
        }
        self.dirty = true;
    }

    fn set_attribute(
        &mut self,
        name: &'static str,
        _ns: Option<&'static str>,
        value: &AttributeValue,
        id: ElementId,
    ) {
        let Some(node) = self.nodes.get_mut(&id) else {
            return;
        };
        if name == NODE_SPEC_ATTR
            && let AttributeValue::Any(any) = value
            && let Some(spec) = any.as_any().downcast_ref::<NodeSpec>()
        {
            let keep_caret = matches!(
                (&node.spec.kind, &spec.kind),
                (
                    NodeKind::TextInput {
                        value: old_value,
                        caret: old_caret,
                        ..
                    },
                    NodeKind::TextInput {
                        value: new_value,
                        caret: new_caret,
                        ..
                    },
                ) if old_value == new_value && old_caret == new_caret
            );
            if !keep_caret {
                node.caret_override = None;
            }
            let keep_scroll = matches!(
                (&node.spec.kind, &spec.kind),
                (
                    NodeKind::ScrollView {
                        scroll_x: old_x,
                        scroll_y: old_y,
                        ..
                    },
                    NodeKind::ScrollView {
                        scroll_x: new_x,
                        scroll_y: new_y,
                        ..
                    },
                ) if old_x == new_x && old_y == new_y
            );
            if !keep_scroll {
                node.scroll_override = None;
            }
            node.spec = spec.clone();
            node.placeholder = false;
            self.dirty = true;
        }
    }

    fn set_node_text(&mut self, value: &str, id: ElementId) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.spec.kind = NodeKind::Text(value.to_string());
            node.placeholder = false;
            self.dirty = true;
        }
    }

    fn create_event_listener(&mut self, name: &'static str, id: ElementId) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.listeners.insert(name);
        }
    }

    fn remove_event_listener(&mut self, name: &'static str, id: ElementId) {
        if let Some(node) = self.nodes.get_mut(&id) {
            node.listeners.remove(name);
        }
    }

    fn remove_node(&mut self, id: ElementId) {
        TuiDomTreeMut(self).remove_subtree(id);
        self.dirty = true;
    }

    fn push_root(&mut self, id: ElementId) {
        self.stack.push(id);
    }
}
