use std::rc::Rc;

use crate::hooks::UiStateSnapshots;
use crate::surface::{PageMountConfig, Renderer};
use crate::transport::HostBinding;
use dioxus_core::{Element, ElementId, VirtualDom};

use crate::tui::theme::TuiPalette;

pub use page_host::{Osc52Sequence, TuiEffect, TuiHostBinding, TuiPageHost};
pub use tree::{TuiDomNode, TuiDomTree};

pub(crate) mod input;
mod mutations;
pub mod page_host;
pub mod tree;

pub type TuiPageComponent = fn() -> Element;

pub struct TuiDom {
    pub(crate) dom: VirtualDom,
    pub(crate) tree: TuiDomTree,
    pub(crate) host: Rc<TuiPageHost>,
    pub(crate) snapshots: UiStateSnapshots,
    pub(crate) focused: Option<ElementId>,
    pub(crate) rebuilt: bool,
}

impl From<&TuiDom> for Option<ElementId> {
    fn from(dom: &TuiDom) -> Self {
        dom.focused
    }
}

impl From<(TuiPageComponent, u64, TuiPalette)> for TuiDom {
    fn from(
        (component, navigation_revision, palette): (TuiPageComponent, u64, TuiPalette),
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
}
