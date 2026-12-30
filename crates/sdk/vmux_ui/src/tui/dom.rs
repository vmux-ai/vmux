use std::future::Future;
use std::mem;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use crate::hooks::UiStateSnapshots;
use crate::surface::{PageMountConfig, Renderer};
use crate::transport::HostBinding;
use dioxus_core::{Element, ElementId, VirtualDom};

use crate::tui::elements::NodeKind;
use crate::tui::theme::TuiPalette;

pub use page_host::{Osc52Sequence, TuiEffect, TuiHostBinding, TuiPageHost};
pub(crate) use tree::TuiDomTreeMut;
pub use tree::{TuiDomNode, TuiDomTree};

pub(crate) mod input;
mod mutations;
pub mod page_host;
pub mod tree;

pub type TuiPageComponent = fn() -> Element;

pub struct TuiDom {
    pub(super) dom: VirtualDom,
    pub(super) tree: TuiDomTree,
    pub(super) host: Rc<TuiPageHost>,
    snapshots: UiStateSnapshots,
    pub(super) focused: Option<ElementId>,
    rebuilt: bool,
}

pub(crate) struct TuiDomMut<'a>(pub(crate) &'a mut TuiDom);

impl From<&TuiDom> for Option<ElementId> {
    fn from(dom: &TuiDom) -> Self {
        dom.focused
    }
}

impl TuiDom {
    pub fn mount_with_palette(
        component: TuiPageComponent,
        navigation_revision: u64,
        palette: TuiPalette,
    ) -> Self {
        let host = Rc::new(TuiPageHost::from(navigation_revision));
        let snapshots = UiStateSnapshots::default();
        let dom = VirtualDom::from(PageMountConfig {
            component,
            renderer: Renderer::Tui,
            snapshots: snapshots.clone(),
            host: Some(HostBinding::from(TuiHostBinding(host.clone()))),
        });
        dom.provide_root_context(palette);
        Self {
            dom,
            tree: TuiDomTree::from(palette.0),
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

    pub fn deliver_host_bytes(&self, id: &str, bytes: &[u8]) -> bool {
        let mut listeners = {
            let mut state = self.host.state.borrow_mut();
            let Some(entries) = state.listeners.get_mut(id) else {
                return false;
            };
            mem::take(entries)
        };
        let mut delivered = false;
        let mut retained = Vec::with_capacity(listeners.len());
        for mut listener in listeners.drain(..) {
            delivered = true;
            if listener(bytes) {
                retained.push(listener);
            }
        }
        if !retained.is_empty() {
            let mut state = self.host.state.borrow_mut();
            let slot = state.listeners.entry(id.to_string()).or_default();
            retained.append(slot);
            *slot = retained;
        }
        delivered
    }

    pub fn drain_outbound(&self) -> Vec<(String, Vec<u8>)> {
        mem::take(&mut self.host.state.borrow_mut().outbound)
    }

    pub fn drain_effects(&self) -> Vec<TuiEffect> {
        mem::take(&mut self.host.state.borrow_mut().effects)
    }

    pub(super) fn active_text_input(&self, modal: Option<ElementId>) -> Option<ElementId> {
        let in_scope = |id: ElementId| modal.is_none_or(|m| self.tree.is_descendant(id, m));
        if let Some(id) = self.focused
            && in_scope(id)
            && let Some(node) = self.tree.node(id)
        {
            if matches!(node.spec.kind, NodeKind::TextInput { .. }) {
                return Some(id);
            }
            if node.spec.focusable && !matches!(node.spec.kind, NodeKind::Modal { .. }) {
                return None;
            }
        }
        let mut stack = vec![ElementId(0)];
        while let Some(id) = stack.pop() {
            let Some(node) = self.tree.node(id) else {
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
        let palette = self.0.tree.palette;
        self.0.tree = TuiDomTree::from(palette);
        self.0.dom.rebuild(&mut self.0.tree);
        self.0.snapshots.finish_restore();
        self.0.rebuilt = true;
        let mut context = Context::from_waker(waker);
        if pin!(self.0.dom.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            waker.wake_by_ref();
        }
    }

    pub fn render(self, waker: &Waker) -> bool {
        if !self.0.rebuilt {
            TuiDomMut(self.0).rebuild(waker);
            return true;
        }
        let mut context = Context::from_waker(waker);
        let has_work = matches!(
            pin!(self.0.dom.wait_for_work()).poll(&mut context),
            Poll::Ready(())
        );
        if !has_work {
            return self.0.tree.is_dirty();
        }
        self.0.dom.render_immediate(&mut self.0.tree);
        let mut context = Context::from_waker(waker);
        if pin!(self.0.dom.wait_for_work())
            .poll(&mut context)
            .is_ready()
        {
            waker.wake_by_ref();
        }
        true
    }
}
