use crate::surface::{SURFACE_SPEC_ATTR, SurfaceNodeSpec};
use dioxus_core::{
    AttributeValue, ElementId, Template, TemplateAttribute, TemplateNode, WriteMutations,
};
use vmux_flex::Display;

use crate::tui::elements::{NODE_SPEC_ATTR, NodeKind, NodeSpec};
use crate::tui::surface_bridge::SurfaceTranslation;

use super::tree::{TuiDomNode, TuiDomTree};

impl WriteMutations for TuiDomTree {
    fn append_children(&mut self, id: ElementId, m: usize) {
        let start = self.stack.len().saturating_sub(m);
        let added = self.stack.split_off(start);
        for &child in &added {
            if let Some(old_parent) = self.nodes.get(&child).and_then(|node| node.parent)
                && let Some(parent_node) = self.nodes.get_mut(&old_parent)
            {
                parent_node.children.retain(|entry| *entry != child);
            }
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
        let mut resolved = Some(top);
        for &index in path {
            let Some(current) = resolved else {
                break;
            };
            resolved = self
                .nodes
                .get(&current)
                .and_then(|node| node.children.get(usize::from(index)).copied());
        }
        if let Some(old) = resolved
            && old != id
            && let Some(mut node) = self.nodes.remove(&old)
        {
            node.id = id;
            let parent = node.parent;
            let children = node.children.clone();
            self.nodes.insert(id, node);
            if let Some(parent_id) = parent
                && let Some(parent_node) = self.nodes.get_mut(&parent_id)
            {
                for slot in &mut parent_node.children {
                    if *slot == old {
                        *slot = id;
                    }
                }
            }
            for child_id in children {
                if let Some(child) = self.nodes.get_mut(&child_id) {
                    child.parent = Some(id);
                }
            }
            for slot in &mut self.stack {
                if *slot == old {
                    *slot = id;
                }
            }
        }
        self.dirty = true;
    }

    fn create_placeholder(&mut self, id: ElementId) {
        let mut node = TuiDomNode::from(id);
        node.spec.style.display = Display::None;
        node.placeholder = true;
        self.nodes.insert(id, node);
        self.stack.push(id);
        self.dirty = true;
    }

    fn create_text_node(&mut self, value: &str, id: ElementId) {
        self.nodes
            .insert(id, TuiDomNode::from((id, value.to_string())));
        self.stack.push(id);
        self.dirty = true;
    }

    fn load_template(&mut self, template: Template, index: usize, id: ElementId) {
        let Some(root) = template.roots.get(index) else {
            self.create_placeholder(id);
            return;
        };
        let mut pending: Vec<(Option<ElementId>, &TemplateNode, Option<ElementId>)> =
            vec![(None, root, Some(id))];
        while let Some((parent_id, template_node, assigned_id)) = pending.pop() {
            let node_id = assigned_id.unwrap_or_else(|| {
                let next = ElementId(self.next_anonymous);
                self.next_anonymous = self.next_anonymous.wrapping_add(1);
                next
            });
            let mut node = match template_node {
                TemplateNode::Element { attrs, .. } => {
                    let mut element = TuiDomNode::from(node_id);
                    for attr in *attrs {
                        if let TemplateAttribute::Static { name, value, .. } = attr
                            && *name == "id"
                        {
                            element.spec.id = Some((*value).to_string());
                        }
                    }
                    element
                }
                TemplateNode::Text { text } => TuiDomNode::from((node_id, (*text).to_string())),
                TemplateNode::Dynamic { .. } => {
                    let mut placeholder = TuiDomNode::from(node_id);
                    placeholder.spec.style.display = Display::None;
                    placeholder.placeholder = true;
                    placeholder
                }
            };
            node.parent = parent_id;
            self.nodes.insert(node_id, node);
            if let Some(parent_id) = parent_id
                && let Some(parent) = self.nodes.get_mut(&parent_id)
            {
                parent.children.push(node_id);
            }
            if let TemplateNode::Element { children, .. } = template_node {
                for child in children.iter().rev() {
                    pending.push((Some(node_id), child, None));
                }
            }
        }
        self.stack.push(id);
        self.dirty = true;
    }

    fn replace_node_with(&mut self, id: ElementId, m: usize) {
        let start = self.stack.len().saturating_sub(m);
        let replacement = self.stack.split_off(start);
        if let Some(parent_id) = self.nodes.get(&id).and_then(|node| node.parent) {
            for &child in &replacement {
                if let Some(old_parent) = self.nodes.get(&child).and_then(|node| node.parent)
                    && let Some(parent_node) = self.nodes.get_mut(&old_parent)
                {
                    parent_node.children.retain(|entry| *entry != child);
                }
                if let Some(node) = self.nodes.get_mut(&child) {
                    node.parent = Some(parent_id);
                }
            }
            if let Some(parent) = self.nodes.get_mut(&parent_id)
                && let Some(pos) = parent.children.iter().position(|child| *child == id)
            {
                parent.children.splice(pos..=pos, replacement);
            }
            if let Some(node) = self.nodes.get_mut(&id) {
                node.parent = None;
            }
            let mut stack = vec![id];
            while let Some(current) = stack.pop() {
                if let Some(node) = self.nodes.remove(&current) {
                    stack.extend(node.children);
                }
            }
        }
        self.dirty = true;
    }

    fn replace_placeholder_with_nodes(&mut self, path: &'static [u8], m: usize) {
        let start = self.stack.len().saturating_sub(m);
        let replacement = self.stack.split_off(start);
        let Some(&top) = self.stack.last() else {
            return;
        };
        let mut resolved = Some(top);
        for &index in path {
            let Some(current) = resolved else {
                break;
            };
            resolved = self
                .nodes
                .get(&current)
                .and_then(|node| node.children.get(usize::from(index)).copied());
        }
        if let Some(target) = resolved
            && let Some(parent_id) = self.nodes.get(&target).and_then(|node| node.parent)
        {
            for &child in &replacement {
                if let Some(old_parent) = self.nodes.get(&child).and_then(|node| node.parent)
                    && let Some(parent_node) = self.nodes.get_mut(&old_parent)
                {
                    parent_node.children.retain(|entry| *entry != child);
                }
                if let Some(node) = self.nodes.get_mut(&child) {
                    node.parent = Some(parent_id);
                }
            }
            if let Some(parent) = self.nodes.get_mut(&parent_id)
                && let Some(pos) = parent.children.iter().position(|child| *child == target)
            {
                parent.children.splice(pos..=pos, replacement);
            }
            if let Some(node) = self.nodes.get_mut(&target) {
                node.parent = None;
            }
            let mut stack = vec![target];
            while let Some(current) = stack.pop() {
                if let Some(node) = self.nodes.remove(&current) {
                    stack.extend(node.children);
                }
            }
        }
        self.dirty = true;
    }

    fn insert_nodes_after(&mut self, id: ElementId, m: usize) {
        let start = self.stack.len().saturating_sub(m);
        let inserted = self.stack.split_off(start);
        let Some(parent_id) = self.nodes.get(&id).and_then(|node| node.parent) else {
            return;
        };
        for &child in &inserted {
            if let Some(old_parent) = self.nodes.get(&child).and_then(|node| node.parent)
                && let Some(parent_node) = self.nodes.get_mut(&old_parent)
            {
                parent_node.children.retain(|entry| *entry != child);
            }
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
        let start = self.stack.len().saturating_sub(m);
        let inserted = self.stack.split_off(start);
        let Some(parent_id) = self.nodes.get(&id).and_then(|node| node.parent) else {
            return;
        };
        for &child in &inserted {
            if let Some(old_parent) = self.nodes.get(&child).and_then(|node| node.parent)
                && let Some(parent_node) = self.nodes.get_mut(&old_parent)
            {
                parent_node.children.retain(|entry| *entry != child);
            }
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
        let translated = if name == NODE_SPEC_ATTR
            && let AttributeValue::Any(any) = value
            && let Some(spec) = any.as_any().downcast_ref::<NodeSpec>()
        {
            Some(spec.clone())
        } else if name == SURFACE_SPEC_ATTR
            && let AttributeValue::Any(any) = value
            && let Some(spec) = any.as_any().downcast_ref::<SurfaceNodeSpec>()
        {
            Some(NodeSpec::from(SurfaceTranslation {
                spec,
                palette: self.palette,
            }))
        } else {
            None
        };
        let Some(spec) = translated else {
            return;
        };
        let Some(node) = self.nodes.get_mut(&id) else {
            return;
        };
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
        node.spec = spec;
        node.placeholder = false;
        self.dirty = true;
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
        if let Some(parent_id) = self.nodes.get(&id).and_then(|node| node.parent)
            && let Some(parent_node) = self.nodes.get_mut(&parent_id)
        {
            parent_node.children.retain(|child| *child != id);
        }
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            if let Some(node) = self.nodes.remove(&current) {
                stack.extend(node.children);
            }
        }
        self.dirty = true;
    }

    fn push_root(&mut self, id: ElementId) {
        self.stack.push(id);
    }
}
