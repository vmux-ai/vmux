use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use dioxus_core::{Element, ElementId, VirtualDom};
use vmux_ui::hooks::UiStateSnapshots;
use vmux_ui::transport::HostBinding;

pub use input::TuiDomQuery;
pub use page_host::{TuiEffect, TuiPageHost};
pub use tree::{TuiDomNode, TuiDomTree, TuiDomTreeMut};

use crate::elements::ScrollWheelEvent;
use crate::input::{TuiKeyEvent, TuiMouseEvent};
use input::DomInputDispatch;

pub mod input;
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
        self.0.dispatch_key_input(key)
    }

    pub fn dispatch_paste(self, pasted: &str) -> bool {
        self.0.dispatch_paste_input(pasted)
    }

    pub fn dispatch_mouse(self, target: ElementId, mouse: TuiMouseEvent) -> bool {
        self.0.dispatch_mouse_input(target, mouse)
    }

    pub fn dispatch_wheel(self, target: ElementId, wheel: ScrollWheelEvent) -> bool {
        self.0.dispatch_wheel_input(target, wheel)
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
