use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use dioxus_core::{Element, ElementId, Event, VirtualDom};
use vmux_ui::hooks::UiStateSnapshots;
use vmux_ui::transport::{HostBinding, HostScope};

pub use page_host::{TuiEffect, TuiPageHost};
pub use tree::{TuiDomNode, TuiDomTree, TuiDomTreeMut};

use crate::elements::{
    CHANGE_EVENT, KEY_EVENT, MOUSE_EVENT, NodeKind, SUBMIT_EVENT, ScrollWheelEvent,
    TextChangeEvent, WHEEL_EVENT,
};
use crate::input::{TuiKeyCode, TuiKeyEvent, TuiMouseEvent};

pub mod page_host;
pub mod tree;

pub type TuiPageComponent = fn() -> Element;

pub struct TuiDom {
    dom: VirtualDom,
    tree: TuiDomTree,
    host: Rc<TuiPageHost>,
    snapshots: UiStateSnapshots,
    focused: Option<ElementId>,
    rebuilt: bool,
}

impl TuiDomTree {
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

    pub fn first_listener_within(&self, root: ElementId, event_name: &str) -> Option<ElementId> {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            let Some(node) = self.node(id) else {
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

    pub fn active_text_input(
        &self,
        focused: Option<ElementId>,
        modal: Option<ElementId>,
    ) -> Option<ElementId> {
        let in_scope = |id: ElementId| modal.is_none_or(|m| self.is_descendant(id, m));
        if let Some(id) = focused
            && in_scope(id)
            && self
                .node(id)
                .is_some_and(|node| matches!(node.spec.kind, NodeKind::TextInput { .. }))
        {
            return Some(id);
        }
        let mut stack = vec![ElementId(0)];
        while let Some(id) = stack.pop() {
            let Some(node) = self.node(id) else {
                continue;
            };
            if matches!(node.spec.kind, NodeKind::TextInput { focused: true, .. }) && in_scope(id) {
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
            let node = self.node(id)?;
            if node.spec.focusable {
                return Some(id);
            }
            if boundary == Some(id) {
                return None;
            }
            cursor = node.parent;
        }
        None
    }
}

pub struct TuiDomMut<'a>(pub &'a mut TuiDom);

impl TuiDom {
    pub fn mount(component: TuiPageComponent, navigation_revision: u64) -> Self {
        let host = Rc::new(TuiPageHost::new(navigation_revision));
        let snapshots = UiStateSnapshots::default();
        let dom = VirtualDom::new(component);
        dom.provide_root_context(snapshots.clone());
        dom.provide_root_context(HostBinding(host.clone()));
        Self {
            dom,
            tree: TuiDomTree::default(),
            host,
            snapshots,
            focused: None,
            rebuilt: false,
        }
    }

    pub fn tree(&self) -> &TuiDomTree {
        &self.tree
    }

    pub fn host(&self) -> &Rc<TuiPageHost> {
        &self.host
    }

    pub fn focused(&self) -> Option<ElementId> {
        self.focused
    }

    pub fn deliver_host_bytes(&self, id: &str, bytes: &[u8]) -> bool {
        self.host.deliver(id, bytes)
    }

    pub fn drain_outbound(&self) -> Vec<(String, Vec<u8>)> {
        self.host.drain_outbound()
    }

    pub fn drain_effects(&self) -> Vec<TuiEffect> {
        self.host.drain_effects()
    }

    fn prev_char_boundary(&self, text: &str, index: usize) -> usize {
        let mut pos = index.min(text.len());
        if pos == 0 {
            return 0;
        }
        pos -= 1;
        while pos > 0 && !text.is_char_boundary(pos) {
            pos -= 1;
        }
        pos
    }

    fn next_char_boundary(&self, text: &str, index: usize) -> usize {
        let mut pos = index.min(text.len());
        if pos >= text.len() {
            return text.len();
        }
        pos += 1;
        while pos < text.len() && !text.is_char_boundary(pos) {
            pos += 1;
        }
        pos
    }
}

impl<'a> TuiDomMut<'a> {
    pub fn tree_mut(self) -> TuiDomTreeMut<'a> {
        TuiDomTreeMut(&mut self.0.tree)
    }

    pub fn set_focused(self, element: Option<ElementId>) {
        if self.0.focused != element {
            self.0.focused = element;
            TuiDomTreeMut(&mut self.0.tree).mark_dirty();
        }
    }

    pub fn rebuild(self, waker: &Waker) {
        self.0.tree = TuiDomTree::default();
        self.0.dom.rebuild(&mut self.0.tree);
        self.0.snapshots.finish_restore();
        self.0.rebuilt = true;
        TuiDomMut(self.0).arm_waker(waker);
    }

    pub fn render(self, waker: &Waker) -> bool {
        if !self.0.rebuilt {
            TuiDomMut(self.0).rebuild(waker);
            return true;
        }
        if !TuiDomMut(&mut *self.0).has_work(waker) {
            return self.0.tree.is_dirty();
        }
        self.0.dom.render_immediate(&mut self.0.tree);
        TuiDomMut(self.0).arm_waker(waker);
        true
    }

    pub fn dispatch_key(self, key: TuiKeyEvent) -> bool {
        let _scope = HostScope::enter(self.0.host.clone());
        let modal = self.0.tree.topmost_modal();
        if let Some(input_id) = self.0.tree.active_text_input(self.0.focused, modal)
            && TuiDomMut(&mut *self.0).handle_text_input_key(input_id, key)
        {
            return true;
        }
        let modal_open = modal.is_some();
        let target = if let Some(modal) = modal {
            self.0
                .focused
                .filter(|&id| self.0.tree.is_descendant(id, modal))
                .and_then(|id| {
                    self.0
                        .tree
                        .listener_target_within(Some(id), Some(modal), KEY_EVENT)
                })
                .or_else(|| {
                    self.0
                        .tree
                        .listener_target_within(Some(modal), Some(modal), KEY_EVENT)
                })
                .or_else(|| self.0.tree.first_listener_within(modal, KEY_EVENT))
        } else {
            self.0
                .focused
                .and_then(|id| {
                    self.0
                        .tree
                        .listener_target_within(Some(id), None, KEY_EVENT)
                })
                .or_else(|| self.0.tree.first_listener(KEY_EVENT))
        };
        let Some(target) = target else {
            return modal_open;
        };
        let event = Event::new(Rc::new(key) as Rc<dyn std::any::Any>, !modal_open);
        self.0.dom.runtime().handle_event(KEY_EVENT, event, target);
        true
    }

    pub fn dispatch_paste(self, pasted: &str) -> bool {
        let _scope = HostScope::enter(self.0.host.clone());
        let modal = self.0.tree.topmost_modal();
        let Some(input_id) = self.0.tree.active_text_input(self.0.focused, modal) else {
            return false;
        };
        let Some(node) = self.0.tree.node(input_id) else {
            return false;
        };
        let NodeKind::TextInput {
            value,
            caret,
            multiline,
            ..
        } = &node.spec.kind
        else {
            return false;
        };
        let mut next = value.clone();
        let mut insert_at = node.caret_override.unwrap_or(*caret).min(next.len());
        while insert_at > 0 && !next.is_char_boundary(insert_at) {
            insert_at -= 1;
        }
        let cleaned = if *multiline {
            pasted.to_string()
        } else {
            pasted.replace(['\r', '\n'], " ")
        };
        next.insert_str(insert_at, &cleaned);
        let next_caret = insert_at + cleaned.len();
        if let Some(node) = TuiDomTreeMut(&mut self.0.tree).node_mut(input_id) {
            if let NodeKind::TextInput { value, .. } = &mut node.spec.kind {
                *value = next.clone();
            }
            node.caret_override = Some(next_caret);
        }
        let event = Event::new(
            Rc::new(TextChangeEvent {
                value: next,
                caret: next_caret,
            }) as Rc<dyn std::any::Any>,
            false,
        );
        self.0
            .dom
            .runtime()
            .handle_event(CHANGE_EVENT, event, input_id);
        TuiDomTreeMut(&mut self.0.tree).mark_dirty();
        true
    }

    pub fn dispatch_mouse(self, target: ElementId, mouse: TuiMouseEvent) -> bool {
        let _scope = HostScope::enter(self.0.host.clone());
        let modal = self.0.tree.topmost_modal();
        if modal.is_some_and(|m| !self.0.tree.is_descendant(target, m)) {
            return false;
        }
        let Some(listener) = self
            .0
            .tree
            .listener_target_within(Some(target), modal, MOUSE_EVENT)
        else {
            return false;
        };
        let event = Event::new(Rc::new(mouse) as Rc<dyn std::any::Any>, modal.is_none());
        self.0
            .dom
            .runtime()
            .handle_event(MOUSE_EVENT, event, listener);
        true
    }

    pub fn dispatch_wheel(self, target: ElementId, wheel: ScrollWheelEvent) -> bool {
        let _scope = HostScope::enter(self.0.host.clone());
        let modal = self.0.tree.topmost_modal();
        if modal.is_some_and(|m| !self.0.tree.is_descendant(target, m)) {
            return false;
        }
        if let Some(node) = TuiDomTreeMut(&mut self.0.tree).node_mut(target)
            && let NodeKind::ScrollView {
                scroll_x, scroll_y, ..
            } = node.spec.kind
        {
            let (cur_x, cur_y) = node.scroll_override.unwrap_or((scroll_x, scroll_y));
            let next_y = if wheel.delta_y < 0 {
                cur_y.saturating_sub(wheel.delta_y.unsigned_abs())
            } else {
                cur_y.saturating_add(wheel.delta_y as u16)
            };
            node.scroll_override = Some((cur_x, next_y));
            TuiDomTreeMut(&mut self.0.tree).mark_dirty();
        }
        let Some(listener) = self
            .0
            .tree
            .listener_target_within(Some(target), modal, WHEEL_EVENT)
        else {
            return false;
        };
        let event = Event::new(Rc::new(wheel) as Rc<dyn std::any::Any>, modal.is_none());
        self.0
            .dom
            .runtime()
            .handle_event(WHEEL_EVENT, event, listener);
        true
    }

    fn handle_text_input_key(self, input_id: ElementId, key: TuiKeyEvent) -> bool {
        let Some(node) = self.0.tree.node(input_id) else {
            return false;
        };
        let NodeKind::TextInput {
            value,
            caret,
            multiline,
            ..
        } = &node.spec.kind
        else {
            return false;
        };
        let mut next = value.clone();
        let mut pos = node.caret_override.unwrap_or(*caret).min(next.len());
        while pos > 0 && !next.is_char_boundary(pos) {
            pos -= 1;
        }
        let multiline = *multiline;
        let has_key_listener = node.listeners.contains(KEY_EVENT);
        match key.code {
            TuiKeyCode::Esc => {
                if has_key_listener {
                    let event = Event::new(Rc::new(key) as Rc<dyn std::any::Any>, false);
                    self.0
                        .dom
                        .runtime()
                        .handle_event(KEY_EVENT, event, input_id);
                    return true;
                }
                return false;
            }
            TuiKeyCode::Enter
                if !multiline
                    || key.modifiers.ctrl
                    || key.modifiers.alt
                    || key.modifiers.super_key =>
            {
                let event = Event::new(Rc::new(next) as Rc<dyn std::any::Any>, false);
                self.0
                    .dom
                    .runtime()
                    .handle_event(SUBMIT_EVENT, event, input_id);
                return true;
            }
            TuiKeyCode::Enter => {
                next.insert(pos, '\n');
                pos += 1;
            }
            TuiKeyCode::Char(ch)
                if !key.modifiers.ctrl && !key.modifiers.alt && !key.modifiers.super_key =>
            {
                next.insert(pos, ch);
                pos += ch.len_utf8();
            }
            TuiKeyCode::Backspace => {
                if pos == 0 {
                    return true;
                }
                let prev = self.0.prev_char_boundary(&next, pos);
                next.drain(prev..pos);
                pos = prev;
            }
            TuiKeyCode::Delete => {
                if pos < next.len() {
                    let after = self.0.next_char_boundary(&next, pos);
                    next.drain(pos..after);
                }
            }
            TuiKeyCode::Left => pos = self.0.prev_char_boundary(&next, pos),
            TuiKeyCode::Right => pos = self.0.next_char_boundary(&next, pos),
            TuiKeyCode::Home => pos = 0,
            TuiKeyCode::End => pos = next.len(),
            _ => return false,
        }
        if let Some(node) = TuiDomTreeMut(&mut self.0.tree).node_mut(input_id) {
            if let NodeKind::TextInput { value, .. } = &mut node.spec.kind {
                *value = next.clone();
            }
            node.caret_override = Some(pos);
        }
        let payload = Rc::new(TextChangeEvent {
            value: next,
            caret: pos,
        }) as Rc<dyn std::any::Any>;
        self.0
            .dom
            .runtime()
            .handle_event(CHANGE_EVENT, Event::new(payload, false), input_id);
        TuiDomTreeMut(&mut self.0.tree).mark_dirty();
        true
    }

    fn has_work(self, waker: &Waker) -> bool {
        let mut context = Context::from_waker(waker);
        matches!(
            std::pin::pin!(self.0.dom.wait_for_work()).poll(&mut context),
            Poll::Ready(())
        )
    }

    fn arm_waker(self, waker: &Waker) {
        let mut context = Context::from_waker(waker);
        if std::pin::pin!(self.0.dom.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            waker.wake_by_ref();
        }
    }
}
