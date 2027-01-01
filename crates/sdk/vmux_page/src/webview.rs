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
use crate::webview::dom::{
    CancelledReads, Dom, DomDelivered, DomInstanceUpdated, DomInteractionEpoch, DomRemounted,
    FrameResponse,
};
#[cfg(native_webview)]
use crate::webview::embed::LifecycleUpdate;

#[cfg(native_webview)]
pub use crate::platform::{
    PlatformWebView, WebViewAppearance, WebViewCornerRadius, WebViewFocus, WebViewFocusRing,
    WebViewOpacity, WebViewPresentationSettled, WebViewReload, WebViewSiblingOrder,
};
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
pub use builder::{BuiltWebView, WryWebViewBuilder};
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
pub use embed::{AssetReply, AssetResponse, Assets, Embedding, LifecycleSink, Outbox};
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
            document_url: page.document_url.unwrap_or(page.url),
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
impl From<(bool, u64)> for PageInteractiveState {
    fn from((interactive, ipc_epoch): (bool, u64)) -> Self {
        Self {
            blocked: !interactive,
            ipc_epoch,
            sync_pending: false,
            sync_attempted: false,
        }
    }
}

#[cfg(native_webview)]
impl From<(PageInteractiveState, bool)> for PageInteractiveState {
    fn from((mut state, interactive): (PageInteractiveState, bool)) -> Self {
        let blocked = !interactive;
        if state.blocked != blocked {
            state.blocked = blocked;
            state.ipc_epoch = state.ipc_epoch.wrapping_add(1).max(1);
        }
        state.sync_pending = true;
        state.sync_attempted = false;
        state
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
    pub outbox: Outbox,
    pub(crate) waker: Waker,
    pub(crate) load_events: Rc<RefCell<Vec<WebViewLoadEvent>>>,
    pub(crate) mirror: CallbackMirror,
}

#[cfg(native_webview)]
#[derive(Clone, Copy)]
pub struct WebViewNavigation(pub bool);

#[cfg(native_webview)]
impl
    From<(
        &WryWebView,
        &mut PageRouteState,
        &'static Page,
        &str,
        crate::Instance,
    )> for WebViewNavigation
{
    fn from(
        (view, route, page, url, instance): (
            &WryWebView,
            &mut PageRouteState,
            &'static Page,
            &str,
            crate::Instance,
        ),
    ) -> Self {
        let previous = view.mirror.page.get();
        let document_changed =
            previous.document_url.unwrap_or(previous.url) != page.document_url.unwrap_or(page.url);
        let remounted = !crate::DomPreserved::from((previous, page)).0;
        *route = PageRouteState::from(page);
        view.mirror.page.set(page);
        if remounted {
            let _ = DomRemounted::from((&view.dom, page.component, instance));
        } else {
            let _ = DomInstanceUpdated::from((&view.dom, instance));
        }
        if let Some(handler) = &view.outbox.on_page {
            handler(url);
        }
        if document_changed {
            let target = PlatformDocumentUrl::from(page.document_url.unwrap_or(page.url)).0;
            if let Err(error) = view.raw.load_url(&target) {
                error!("vmux_page: navigation failed for {}: {error}", page.url);
            }
        }
        Self(remounted)
    }
}

#[cfg(native_webview)]
impl From<&WryWebView> for u64 {
    fn from(view: &WryWebView) -> Self {
        view.dom.navigation_revision.get()
    }
}

#[cfg(native_webview)]
#[derive(Clone, Copy)]
pub struct WebViewDomFlush;

#[cfg(native_webview)]
impl From<&WryWebView> for WebViewDomFlush {
    fn from(view: &WryWebView) -> Self {
        let _ = FrameResponse::from(&view.dom);
        Self
    }
}

#[cfg(native_webview)]
#[derive(Clone, Copy)]
pub struct WebViewEventDelivered(pub bool);

#[cfg(native_webview)]
impl From<(&WryWebView, &str, &[u8])> for WebViewEventDelivered {
    fn from((view, id, payload): (&WryWebView, &str, &[u8])) -> Self {
        Self(DomDelivered::from((&view.dom, id, payload)).0)
    }
}

#[cfg(native_webview)]
impl From<(&WryWebView, &str, &dyn Any)> for WebViewEventDelivered {
    fn from((view, id, value): (&WryWebView, &str, &dyn Any)) -> Self {
        let _reactor = view.dom.reactor.enter();
        let Ok(mut borrowed) = view.dom.host.typed_listeners.try_borrow_mut() else {
            warn!("vmux_page: a host emit arrived while the page was registering listeners");
            return Self(false);
        };
        let Some(mut registered) = borrowed.remove(id) else {
            return Self(false);
        };
        drop(borrowed);
        if registered.is_empty() {
            return Self(false);
        }
        registered.retain_mut(|listener| listener(value));
        view.dom.host.waker.wake_by_ref();
        (view.dom.host.lifecycle.0)(LifecycleUpdate::HostEventDelivered);
        if let Ok(mut borrowed) = view.dom.host.typed_listeners.try_borrow_mut() {
            if let Some(mut added) = borrowed.remove(id) {
                registered.append(&mut added);
            }
            if !registered.is_empty() {
                borrowed.insert(id.to_string(), registered);
            }
        }
        Self(true)
    }
}

#[cfg(native_webview)]
#[derive(Clone, Copy)]
pub struct WebViewInteractionDisabled;

#[cfg(native_webview)]
impl From<&WryWebView> for WebViewInteractionDisabled {
    fn from(view: &WryWebView) -> Self {
        let previous_epoch = view.mirror.ipc_epoch.get();
        if !view.mirror.blocked.replace(true) {
            let _ = CancelledReads::from(&view.dom);
            let epoch = previous_epoch.wrapping_add(1).max(1);
            view.mirror.ipc_epoch.set(epoch);
            let _ = DomInteractionEpoch::from((&view.dom, previous_epoch));
        }
        let script = format!(
            "(()=>{{globalThis.__vmuxIpcEpoch={};const apply=()=>{{if(document.activeElement instanceof HTMLElement)document.activeElement.blur();if(document.body)document.body.inert=true;}};if(document.body)apply();else document.addEventListener('DOMContentLoaded',apply,{{once:true}});}})();",
            view.mirror.ipc_epoch.get()
        );
        if let Err(error) = view.raw.evaluate_script(&script) {
            error!("vmux_page: script evaluation failed: {error}");
            view.waker.wake_by_ref();
        }
        Self
    }
}
