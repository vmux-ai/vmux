pub use contract::PageContractPlugin;
pub use event_request::{EventOutcome, EventRequest, EventRequestError};
#[cfg(feature = "host")]
pub use extract::{ExtractUiStatePlugin, ExtractUiStateSet};
pub use history_swipe::{HistoryDirection, HistorySwipe};
#[cfg(feature = "host")]
pub use host::{
    AttachHostedPage, Bounds, FocusRequest, HostConfig, HostMode, HostedPage, HostedPagePlugin,
    Lifecycle, PageHostSet, Root, ScriptRequest, Stylesheet,
};
#[cfg(feature = "hot-reload")]
pub use host_hot_reload::{HotReloadPlugin, HotReloadStylesheet, StylesheetReloaded};
pub use instance::{Instance, InstanceContext, Scope};
pub use lifecycle::LifecycleUpdate;
#[cfg(feature = "mobile")]
pub use mobile::{MobileConfig, MobilePagePlugin, MobileRuntime};
pub use overlay_slot::{
    LayoutOverlayActivation, LayoutOverlayFrame, LayoutOverlayPlugin, LayoutOverlayRenderer,
    LayoutOverlayRenderers, LayoutOverlaySlots, RegisteredLayoutOverlay,
};
pub use page::{Appearance, ContractBinding, DomPreserved, Page};
pub use page_dom::{Dom, PageComponent};
pub use registration::{Catalog, CatalogPage, PagePlugin, Placement, Registration, RegistrationId};
pub use shell::InterpreterShell;
pub use vmux_api as api;
#[cfg(feature = "host")]
pub use vmux_flex::FlexPlugin;
pub use vmux_macro::page;
#[cfg(native_webview)]
pub use webview::{
    AssetReply, AssetResponse, Assets, BuiltWebView, Embedding, InteractiveState, LifecycleSink,
    NavigationCommitted, Outbox, PlatformWebView, RouteState, SiblingOrder, SurfaceAppearance,
    WebViewAppearance, WebViewCornerRadius, WebViewDomFlush, WebViewEventDelivered, WebViewFocus,
    WebViewFocusRing, WebViewInteractionDisabled, WebViewLoadEvent, WebViewNavigation,
    WebViewOpacity, WebViewPlatformContext, WebViewPresentationSettled, WebViewReload,
    WebViewSiblingOrder, WryWebView, WryWebViewBuilder, WryWebViewPlugin, WryWebViewSet,
    WryWebViewState, WryWebViews,
};

#[cfg(feature = "bridge")]
pub mod bridge;
mod contract;
mod event_request;
#[cfg(feature = "host")]
mod extract;
mod history_swipe;
#[cfg(feature = "host")]
pub mod host;
#[cfg(feature = "hot-reload")]
mod host_hot_reload;
mod instance;
mod lifecycle;
#[cfg(feature = "mobile")]
pub mod mobile;
mod overlay_slot;
mod page;
mod page_dom;
mod page_dom_converter;
#[cfg(native_webview)]
mod platform;
mod registration;
mod shell;
#[cfg(feature = "hot-reload")]
mod storage;

#[cfg(any(feature = "webview", native_webview))]
pub mod webview;
