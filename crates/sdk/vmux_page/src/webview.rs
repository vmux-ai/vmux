use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::task::Waker;

use bevy_ecs::prelude::{Bundle, Component, Entity};
use tracing::error;

use crate::page::Page;
use crate::webview::dom::Dom;
use crate::webview::route::PageRoutes;

pub use crate::platform::PlatformWebView;
pub use builder::WryWebViewBuilder;
pub use embed::{AssetReply, Assets, Embedding, LifecycleSink, Outbox};
pub(crate) use frame::InitialFrame;
pub use plugin::{WryWebViewPlugin, WryWebViewSet};

mod builder;
mod dom;
mod dom_request;
mod element;
mod embed;
mod event_selection;
mod frame;
mod measurement;
mod plugin;
mod report;
pub(crate) mod route;
mod shim;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Appearance {
    Light,
    Dark,
    System,
}

impl Appearance {
    pub(crate) fn surface_rgba(self, transparent: bool) -> (u8, u8, u8, u8) {
        if transparent {
            return (0, 0, 0, 0);
        }
        match self {
            Self::Light => (240, 240, 240, 255),
            Self::Dark | Self::System => (20, 20, 20, 255),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SiblingOrder {
    Front,
    Back,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebViewLoadEvent {
    NavigationCommitted,
    DocumentFinished,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRouteState {
    pub url: &'static str,
    pub document_url: &'static str,
    pub dom_group: Option<&'static str>,
    pub transparent: bool,
}

impl From<&'static Page> for PageRouteState {
    fn from(page: &'static Page) -> Self {
        Self {
            url: page.url,
            document_url: page.document_url(),
            dom_group: page.dom_group,
            transparent: page.transparent,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSurfaceAppearance(pub Appearance);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageInteractiveState {
    pub blocked: bool,
    pub ipc_epoch: u64,
    pub sync_pending: bool,
    pub sync_attempted: bool,
}

impl PageInteractiveState {
    pub fn new(interactive: bool, ipc_epoch: u64) -> Self {
        Self {
            blocked: !interactive,
            ipc_epoch,
            sync_pending: false,
            sync_attempted: false,
        }
    }

    pub fn with_interactive(mut self, interactive: bool) -> Self {
        let blocked = !interactive;
        if self.blocked != blocked {
            self.blocked = blocked;
            self.ipc_epoch = self.ipc_epoch.wrapping_add(1).max(1);
        }
        self.sync_pending = true;
        self.sync_attempted = false;
        self
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageNavigationCommitted(pub bool);

#[derive(Bundle, Clone, Copy)]
pub struct WryWebViewState {
    pub route: PageRouteState,
    pub appearance: PageSurfaceAppearance,
    pub interactive: PageInteractiveState,
    pub navigation_committed: PageNavigationCommitted,
}

pub(crate) struct CallbackMirror {
    pub(crate) page: Rc<Cell<&'static Page>>,
    pub(crate) appearance: Rc<Cell<Appearance>>,
    pub(crate) blocked: Rc<Cell<bool>>,
    pub(crate) ipc_epoch: Rc<Cell<u64>>,
}

#[derive(Default)]
pub struct WebViewPlatformContext(pub(crate) crate::platform::PlatformContext);

#[derive(Default)]
pub struct WryWebViews {
    pub active: HashMap<Entity, WryWebView>,
    pub replacements: HashMap<Entity, WryWebView>,
    pub context: WebViewPlatformContext,
}

pub struct WryWebView {
    pub raw: wry::WebView,
    pub(crate) dom: Dom,
    pub(crate) outbox: Outbox,
    pub(crate) waker: Waker,
    pub(crate) load_events: Rc<RefCell<Vec<WebViewLoadEvent>>>,
    pub(crate) mirror: CallbackMirror,
}

impl WryWebView {
    pub fn navigate(
        &self,
        route: &mut PageRouteState,
        page: &'static Page,
        url: &str,
        instance: crate::Instance,
    ) -> bool {
        let previous = self.mirror.page.get();
        let document_changed = previous.document_url() != page.document_url();
        let remounted = !previous.preserves_dom_for(page);
        *route = PageRouteState::from(page);
        self.mirror.page.set(page);
        if remounted {
            self.dom.remount(page.component, instance);
        } else {
            self.dom.update_instance(instance);
        }
        self.outbox.set_page(url);
        if document_changed {
            let target = PageRoutes::platform_document_url(page);
            if let Err(error) = self.raw.load_url(&target) {
                error!("vmux_page: navigation failed for {}: {error}", page.url);
            }
        }
        remounted
    }

    pub fn navigation_revision(&self) -> u64 {
        self.dom.navigation_revision().get()
    }

    pub fn set_url(&self, url: &str) {
        self.outbox.set_page(url);
    }

    pub fn flush_dom(&self) {
        self.dom.flush_to_page();
    }

    pub fn deliver(&self, id: &str, payload: &[u8]) -> bool {
        self.dom.deliver(id, payload)
    }

    pub fn deliver_typed(&self, id: &str, value: &dyn std::any::Any) -> bool {
        self.dom.deliver_typed(id, value)
    }

    pub fn disable_interaction(&self) {
        let previous_epoch = self.mirror.ipc_epoch.get();
        if !self.mirror.blocked.replace(true) {
            self.dom.cancel_pending_reads();
            let epoch = previous_epoch.wrapping_add(1).max(1);
            self.mirror.ipc_epoch.set(epoch);
            self.dom.interaction_epoch_changed(previous_epoch);
        }
        let script = format!(
            "(()=>{{globalThis.__vmuxIpcEpoch={};const apply=()=>{{if(document.activeElement instanceof HTMLElement)document.activeElement.blur();if(document.body)document.body.inert=true;}};if(document.body)apply();else document.addEventListener('DOMContentLoaded',apply,{{once:true}});}})();",
            self.mirror.ipc_epoch.get()
        );
        if let Err(error) = self.raw.evaluate_script(&script) {
            error!("vmux_page: script evaluation failed: {error}");
            self.waker.wake_by_ref();
        }
    }
}
