use dioxus_core::{
    AttributeValue, ElementId, Template, TemplateAttribute, TemplateNode, WriteMutations,
};

use crate::elements::{NODE_SPEC_ATTR, NodeKind, NodeSpec};

use super::tree::{TuiDomNode, TuiDomTree};

type DomNodeId = ElementId;

trait TreeMutations {
    fn alloc_temp_id(&mut self) -> DomNodeId;

    fn build_template_node(
        &mut self,
        template_node: &TemplateNode,
        assigned_id: Option<DomNodeId>,
    ) -> DomNodeId;

    fn rebind_id(&mut self, old: ElementId, new: ElementId);

    fn pop_nodes(&mut self, count: usize) -> Vec<ElementId>;

    fn detach(&mut self, id: ElementId);

    fn remove_subtree(&mut self, id: ElementId);

    fn replace_node(&mut self, target: ElementId, replacement: Vec<ElementId>);
}

impl TreeMutations for TuiDomTree {
    fn alloc_temp_id(&mut self) -> DomNodeId {
        let id = ElementId(self.next_anonymous);
        self.next_anonymous = self.next_anonymous.wrapping_add(1);
        id
    }

    fn build_template_node(
        &mut self,
        template_node: &TemplateNode,
        assigned_id: Option<DomNodeId>,
    ) -> DomNodeId {
        let id = assigned_id.unwrap_or_else(|| self.alloc_temp_id());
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
                let child_id = self.build_template_node(child, None);
                if let Some(child_node) = self.nodes.get_mut(&child_id) {
                    child_node.parent = Some(id);
                }
                child_ids.push(child_id);
            }
        }
        node.children = child_ids;
        self.nodes.insert(id, node);
        id
    }

    fn rebind_id(&mut self, old: ElementId, new: ElementId) {
        if old == new {
            return;
        }
        let Some(mut node) = self.nodes.remove(&old) else {
            return;
        };
        node.id = new;
        let parent = node.parent;
        let children = node.children.clone();
        self.nodes.insert(new, node);
        if let Some(parent_id) = parent
            && let Some(parent_node) = self.nodes.get_mut(&parent_id)
        {
            for slot in &mut parent_node.children {
                if *slot == old {
                    *slot = new;
                }
            }
        }
        for child_id in children {
            if let Some(child) = self.nodes.get_mut(&child_id) {
                child.parent = Some(new);
            }
        }
        for slot in &mut self.stack {
            if *slot == old {
                *slot = new;
            }
        }
    }

    fn pop_nodes(&mut self, count: usize) -> Vec<ElementId> {
        let start = self.stack.len().saturating_sub(count);
        self.stack.split_off(start)
    }

    fn detach(&mut self, id: ElementId) {
        let parent = self.nodes.get(&id).and_then(|node| node.parent);
        if let Some(parent_id) = parent
            && let Some(parent_node) = self.nodes.get_mut(&parent_id)
        {
            parent_node.children.retain(|child| *child != id);
        }
        if let Some(node) = self.nodes.get_mut(&id) {
            node.parent = None;
        }
    }

    fn remove_subtree(&mut self, id: ElementId) {
        self.detach(id);
        let Some(node) = self.nodes.remove(&id) else {
            return;
        };
        for child in node.children {
            self.remove_subtree(child);
        }
    }

    fn replace_node(&mut self, target: ElementId, replacement: Vec<ElementId>) {
        let Some(parent_id) = self.nodes.get(&target).and_then(|node| node.parent) else {
            return;
        };
        for &child in &replacement {
            self.detach(child);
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
        self.remove_subtree(target);
    }
}

impl WriteMutations for TuiDomTree {
    fn append_children(&mut self, id: ElementId, m: usize) {
        let added = self.pop_nodes(m);
        for &child in &added {
            self.detach(child);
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
            self.rebind_id(target, id);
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
        let created = self.build_template_node(root, Some(id));
        self.stack.push(created);
        self.dirty = true;
    }

    fn replace_node_with(&mut self, id: ElementId, m: usize) {
        let replacement = self.pop_nodes(m);
        self.replace_node(id, replacement);
        self.dirty = true;
    }

    fn replace_placeholder_with_nodes(&mut self, path: &'static [u8], m: usize) {
        let replacement = self.pop_nodes(m);
        let Some(&top) = self.stack.last() else {
            return;
        };
        if let Some(target) = self.resolve_path(top, path) {
            self.replace_node(target, replacement);
        }
        self.dirty = true;
    }

    fn insert_nodes_after(&mut self, id: ElementId, m: usize) {
        let inserted = self.pop_nodes(m);
        let Some(parent_id) = self.nodes.get(&id).and_then(|node| node.parent) else {
            return;
        };
        for &child in &inserted {
            self.detach(child);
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
        let inserted = self.pop_nodes(m);
        let Some(parent_id) = self.nodes.get(&id).and_then(|node| node.parent) else {
            return;
        };
        for &child in &inserted {
            self.detach(child);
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
        self.remove_subtree(id);
        self.dirty = true;
    }

    fn push_root(&mut self, id: ElementId) {
        self.stack.push(id);
    }
}
