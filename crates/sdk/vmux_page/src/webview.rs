#[cfg(native_webview)]
use std::any::Any;
#[cfg(native_webview)]
use std::cell::{Cell, RefCell};
#[cfg(native_webview)]
use std::collections::HashMap;
#[cfg(native_webview)]
use std::rc::Rc;
#[cfg(native_webview)]
use std::task::Waker;

#[cfg(feature = "webview")]
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Entity;
#[cfg(native_webview)]
use bevy_ecs::prelude::{Bundle, Component};
#[cfg(feature = "webview")]
use bevy_ecs::prelude::{Name, With};
#[cfg(native_webview)]
use tracing::{error, warn};

#[cfg(native_webview)]
use crate::page::Page;
#[cfg(native_webview)]
use crate::platform::PlatformDocumentUrl;
#[cfg(native_webview)]
use crate::webview::dom::{Dom, FrameResponse};
#[cfg(native_webview)]
use crate::webview::embed::LifecycleUpdate;

#[cfg(native_webview)]
pub use crate::platform::PlatformWebView;
#[cfg(feature = "webview")]
pub use automation::{
    ConsoleBuffer, ConsoleEntry, ConsoleRecorded, DispatchedEvals, DispatchedSnapshots,
    DocRevision, EvalCompleted, EvalDispatch, NetworkBuffer, NetworkEntry, NetworkRecorded,
    PageAutomationSet, PageConsoleBuffer, PageConsoleEntry, PageConsoleRecorded,
    PageDispatchedEvals, PageDispatchedSnapshots, PageDocRevision, PageEvalCompleted,
    PageEvalDispatch, PageNetworkBuffer, PageNetworkEntry, PageNetworkRecorded, PageScriptDispatch,
    PageSnapshotCompleted, PageSnapshotDispatch, ScriptDispatch, SnapshotCompleted,
    SnapshotDispatch, WebviewAutomationPlugin,
};
#[cfg(native_webview)]
pub use builder::WryWebViewBuilder;
#[cfg(feature = "webview")]
pub use cookie_consent::{AUTO_REJECT_COOKIE_BANNERS_JS, CookieConsentUrl, SensitiveUrl};
#[cfg(feature = "webview")]
pub use dom_snapshot::{
    Digest, Heading, NATIVE_DOM_SNAPSHOT_JS, PageDigest, PageHeading, PageReference, RawDomNode,
    RawSnapshot, RawViewport, Reference, SnapNode, Snapshot, Viewport, ViewportHit,
};
#[cfg(feature = "webview")]
pub use drag::{
    ClippedDragRegion, DragPointQuery, DragRegionHit, PublishedWindowDragRegions, WindowDragRegion,
};
#[cfg(native_webview)]
pub use embed::{AssetReply, Assets, Embedding, LifecycleSink, Outbox};
#[cfg(native_webview)]
pub(crate) use frame::InitialFrame;
#[cfg(feature = "webview")]
pub use mailbox::{
    CoalescedMetadata, ConsoleReceiver, ConsoleSender, ConsoleUpdate, DrainedLifecycle,
    HostedPageLifecycle, LifecycleBatch, LifecycleBatchEnvelope, LifecycleEnvelope, LifecycleKey,
    LifecycleReceiver, LifecycleSender, MetadataReceiver, MetadataSender, MetadataUpdate,
    PageConsoleReceiver, PageConsoleSender, PageConsoleUpdate, PageLifecycleBatch,
    PageLifecycleBatchEnvelope, PageLifecycleEnvelope, PageLifecycleKey, PageLifecycleReceiver,
    PageLifecycleSender, PageMetadataReceiver, PageMetadataSender, PageMetadataUpdate,
};
#[cfg(native_webview)]
pub use plugin::{WryWebViewPlugin, WryWebViewSet};
#[cfg(feature = "webview")]
pub use scripts::{
    ClickScript, FillScript, HoverScript, InteractionScript, KeyChordScript, ScrollScript,
    SelectScript, ViewportBoundsCheck,
};
#[cfg(feature = "webview")]
pub use window_frame::{
    WindowedFrameHit, WindowedFrameMailbox, WindowedFrameRect, WindowedPageChanged,
    WindowedPageEdgeContains, WindowedPageFrames, WindowedPagePointQuery, WindowedPageRectInput,
};

#[cfg(feature = "webview")]
pub mod automation;
#[cfg(native_webview)]
mod builder;
#[cfg(feature = "webview")]
pub mod cookie_consent;
#[cfg(native_webview)]
mod dom;
#[cfg(native_webview)]
mod dom_request;
#[cfg(feature = "webview")]
pub mod dom_snapshot;
#[cfg(feature = "webview")]
pub mod drag;
#[cfg(native_webview)]
mod element;
#[cfg(native_webview)]
mod embed;
#[cfg(native_webview)]
mod event_selection;
#[cfg(native_webview)]
mod frame;
#[cfg(feature = "webview")]
pub mod mailbox;
#[cfg(native_webview)]
mod measurement;
#[cfg(native_webview)]
mod plugin;
#[cfg(native_webview)]
mod report;
#[cfg(native_webview)]
pub(crate) mod route;
#[cfg(feature = "webview")]
pub mod scripts;
#[cfg(native_webview)]
mod shim;
#[cfg(feature = "webview")]
pub mod window_frame;

#[cfg(feature = "webview")]
pub struct WebviewPlugin;

#[cfg(feature = "webview")]
impl Plugin for WebviewPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WebviewAutomationPlugin);
        if app
            .world_mut()
            .query_filtered::<Entity, With<WindowedPageFrames>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Windowed page frames"),
                WindowedPageFrames::default(),
            ));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<PublishedWindowDragRegions>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Published window drag regions"),
                PublishedWindowDragRegions::default(),
            ));
        }
    }
}

#[cfg(native_webview)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Appearance {
    Light,
    Dark,
    System,
}

#[cfg(native_webview)]
impl From<Appearance> for (u8, u8, u8, u8) {
    fn from(appearance: Appearance) -> Self {
        match appearance {
            Appearance::Light => (240, 240, 240, 255),
            Appearance::Dark | Appearance::System => (20, 20, 20, 255),
        }
    }
}

#[cfg(native_webview)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SiblingOrder {
    Front,
    Back,
}

#[cfg(native_webview)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebViewLoadEvent {
    NavigationCommitted,
    DocumentFinished,
}

#[cfg(native_webview)]
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRouteState {
    pub url: &'static str,
    pub document_url: &'static str,
    pub dom_group: Option<&'static str>,
    pub transparent: bool,
}

#[cfg(native_webview)]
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

#[cfg(native_webview)]
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageSurfaceAppearance(pub Appearance);

#[cfg(native_webview)]
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageInteractiveState {
    pub blocked: bool,
    pub ipc_epoch: u64,
    pub sync_pending: bool,
    pub sync_attempted: bool,
}

#[cfg(native_webview)]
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

#[cfg(native_webview)]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PageNavigationCommitted(pub bool);

#[cfg(native_webview)]
#[derive(Bundle, Clone, Copy)]
pub struct WryWebViewState {
    pub route: PageRouteState,
    pub appearance: PageSurfaceAppearance,
    pub interactive: PageInteractiveState,
    pub navigation_committed: PageNavigationCommitted,
}

#[cfg(native_webview)]
pub(crate) struct CallbackMirror {
    pub(crate) page: Rc<Cell<&'static Page>>,
    pub(crate) appearance: Rc<Cell<Appearance>>,
    pub(crate) blocked: Rc<Cell<bool>>,
    pub(crate) ipc_epoch: Rc<Cell<u64>>,
}

#[cfg(native_webview)]
#[derive(Default)]
pub struct WebViewPlatformContext(pub(crate) crate::platform::PlatformContext);

#[cfg(native_webview)]
#[derive(Default)]
pub struct WryWebViews {
    pub active: HashMap<Entity, WryWebView>,
    pub replacements: HashMap<Entity, WryWebView>,
    pub context: WebViewPlatformContext,
}

#[cfg(native_webview)]
pub struct WryWebView {
    pub raw: wry::WebView,
    pub(crate) dom: Dom,
    pub(crate) outbox: Outbox,
    pub(crate) waker: Waker,
    pub(crate) load_events: Rc<RefCell<Vec<WebViewLoadEvent>>>,
    pub(crate) mirror: CallbackMirror,
}

#[cfg(native_webview)]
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
            let target = PlatformDocumentUrl::from(page.document_url()).0;
            if let Err(error) = self.raw.load_url(&target) {
                error!("vmux_page: navigation failed for {}: {error}", page.url);
            }
        }
        remounted
    }

    pub fn navigation_revision(&self) -> u64 {
        self.dom.navigation_revision.get()
    }

    pub fn set_url(&self, url: &str) {
        self.outbox.set_page(url);
    }

    pub fn flush_dom(&self) {
        let _ = FrameResponse::from(&self.dom);
    }

    pub fn deliver(&self, id: &str, payload: &[u8]) -> bool {
        self.dom.deliver(id, payload)
    }

    pub fn deliver_typed(&self, id: &str, value: &dyn Any) -> bool {
        let _reactor = self.dom.reactor.enter();
        let Ok(mut borrowed) = self.dom.host.typed_listeners.try_borrow_mut() else {
            warn!("vmux_page: a host emit arrived while the page was registering listeners");
            return false;
        };
        let Some(mut registered) = borrowed.remove(id) else {
            return false;
        };
        drop(borrowed);
        if registered.is_empty() {
            return false;
        }
        registered.retain_mut(|listener| listener(value));
        self.dom.host.waker.wake_by_ref();
        (self.dom.host.lifecycle.0)(LifecycleUpdate::HostEventDelivered);
        if let Ok(mut borrowed) = self.dom.host.typed_listeners.try_borrow_mut() {
            if let Some(mut added) = borrowed.remove(id) {
                registered.append(&mut added);
            }
            if !registered.is_empty() {
                borrowed.insert(id.to_string(), registered);
            }
        }
        true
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
