#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(feature = "host")]
use vmux_ecs::page::PageManifestOps;

#[cfg(feature = "host")]
use appearance::BrowserLocaleExt;
#[cfg(feature = "host")]
use bevy::prelude::*;
#[cfg(feature = "host")]
use bevy_cef::core::prelude::{CefEmbeddedHosts, CefSchemeRoute};
#[cfg(feature = "host")]
use bevy_cef::prelude::*;
#[cfg(feature = "host")]
pub use command::{
    NavigationOperation, NavigationRequest, OpenRequest, ShowDevToolsRequest, ZoomChange,
    ZoomRequest,
};
#[cfg(feature = "host")]
pub use host::AgentBrowserResolve;
#[cfg(feature = "host")]
pub use host::WebviewLoadCompleted;
#[cfg(feature = "host")]
pub use host_focus::{HostFocusIntent, HostFocusQuery, HostFocusTarget};
#[cfg(feature = "host")]
pub use infrastructure::{InfrastructureWebview, PopupWebview, RetiredInfrastructureWebview};
#[cfg(feature = "host")]
pub use input::WindowPointerRegions;
#[cfg(feature = "host")]
pub use native_bridge::{WindowedPageFrames, WindowedPageFramesQuery};
#[cfg(feature = "host")]
pub use navigation::OpenHistoryRequest;
#[cfg(feature = "host")]
use platform::BrowserPlatform;
#[cfg(feature = "host")]
pub use popup::{
    PopupBounds, PopupHideRequest, PopupPresented, PopupScriptRequest, PopupWebviewsPlugin,
};
#[cfg(feature = "host")]
pub use schedule::BrowserSchedulePlugin;
#[cfg(feature = "host")]
pub use settings::{
    AutoRejectCookiesSetting, BrowserSettings, BrowserSettingsPlugin, SearchEngineSetting,
};
#[cfg(feature = "tool")]
pub use tool::BrowserToolPlugin;
#[cfg(feature = "host")]
use vmux_ecs::{UiIpcEventPlugin, page::PageManifest};
#[cfg(feature = "host")]
use vmux_layout::event::{
    HeaderAddressFocusRequest, HeaderBackRequest, HeaderForwardRequest,
    HeaderPrivacyMaskToggleRequest, HeaderReloadRequest, HeaderStopRequest, RemoteCopyEvent,
    RemotePairingDismissRequest, RemotePairingShowRequest, RemoteRequest, RemoteRevokeRequest,
    SideSheetProjectOpenRequest, SideSheetProjectPageOpenRequest, SideSheetResizeEvent,
    SideSheetSectionRequest, SideSheetStackActivateRequest, SideSheetStackCloseRequest,
    SideSheetStackCreateRequest, WindowDragRegionEvent,
};
#[cfg(feature = "host")]
pub use vmux_layout::{Browser, Loading};
#[cfg(feature = "host")]
pub use window_drag::{PublishedWindowDragRegions, WindowDragRegion, WindowDragRegions};

#[vmux_feature::manifest]
pub(crate) struct Feature;

#[cfg(feature = "host")]
mod appearance;
#[cfg(feature = "host")]
mod cef_bridge;
#[cfg(feature = "host")]
mod command;
#[cfg(feature = "host")]
mod cookie_consent;
#[cfg(feature = "host")]
mod dom_snapshot;
#[cfg(feature = "host")]
mod frame_rate;
#[cfg(feature = "host")]
mod history_swipe;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod host_focus;
#[cfg(feature = "host")]
mod infrastructure;
#[cfg(feature = "host")]
mod input;
#[cfg(feature = "host")]
mod layout_placement;
#[cfg(feature = "host")]
mod native_bridge;
#[cfg(all(feature = "host", any(target_os = "macos", test)))]
mod native_focus;
#[cfg(feature = "host")]
mod native_history;
#[cfg(feature = "host")]
mod navigation;
#[cfg(feature = "host")]
mod page;
#[cfg(feature = "host")]
mod page_backend;
#[cfg(feature = "host")]
mod page_console;
#[cfg(all(feature = "host", target_os = "macos"))]
mod page_discovery;
#[cfg(feature = "host")]
mod page_eval;
#[cfg(feature = "host")]
mod page_life;
#[cfg(all(feature = "host", target_os = "macos"))]
mod page_lifecycle;
#[cfg(all(feature = "host", target_os = "macos"))]
mod page_mailbox;
#[cfg(feature = "host")]
mod page_network;
#[cfg(feature = "host")]
mod page_read;
#[cfg(feature = "host")]
mod page_scripts;
#[cfg(feature = "host")]
mod page_wait;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod popup;
#[cfg(feature = "host")]
mod present;
#[cfg(feature = "host")]
mod schedule;
#[cfg(feature = "host")]
mod scroll;
#[cfg(feature = "host")]
mod settings;
#[cfg(feature = "host")]
mod snapshot;
#[cfg(feature = "host")]
mod state;
#[cfg(feature = "tool")]
mod tool;
#[cfg(feature = "host")]
mod viewport;
#[cfg(feature = "host")]
mod window_drag;

#[cfg(feature = "host")]
#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
pub(crate) enum BrowserSystemSet {
    ApplyFallbackPageIcons,
    ApplyPendingNavigation,
    DrainLoadingState,
    DrivePendingNavigationSnapshots,
    HostFocusApplied,
    Navigate,
    Scroll,
    Snapshot,
    SpawnPopupStacks,
    SyncCefBackend,
    SyncWindowedCommandBar,
    SyncWindowedFrames,
}

#[cfg(feature = "host")]
#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
pub struct BrowserLoadSet;

#[cfg(feature = "host")]
#[derive(SystemSet, Debug, Hash, PartialEq, Eq, Clone)]
pub struct BrowserOverlaySet;

#[cfg(feature = "host")]
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct HostedPageLifecycle {
    pub mount_revision: u64,
    pub remount_revision: u64,
    pub navigation_revision: u64,
    pub frames_applied: u64,
    pub frame_revision_delivered: u64,
    pub frame_revision_applied: u64,
    pub frame_revision_painted: u64,
    pub frame_pending: bool,
    pub ui_events: u64,
    pub host_events: u64,
    pub hydration_frame_count: Option<u64>,
    pub listeners: usize,
    pub measurements: usize,
}

#[cfg(feature = "host")]
pub trait HostedPageLifecycleState {
    fn painted_after(&self, navigation_revision: u64) -> bool;
}

#[cfg(feature = "host")]
impl HostedPageLifecycleState for HostedPageLifecycle {
    fn painted_after(&self, navigation_revision: u64) -> bool {
        self.navigation_revision > navigation_revision
            && self.frame_revision_painted >= self.navigation_revision
    }
}

#[cfg(feature = "host")]
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct BridgeOrigin(pub &'static str);

#[cfg(feature = "host")]
impl BridgeOrigin {
    const BUILTIN: &[&'static str] = &[
        "vmux.ai",
        "chat.mistral.ai",
        "chat.local.mistral.ai:8443",
        "chromewebstore.google.com",
    ];
}

#[cfg(feature = "host")]
pub struct BrowserPlugin;

#[cfg(feature = "host")]
impl BrowserPlugin {
    fn scheme_routes(embedded_scheme: &str, manifests: &[PageManifest]) -> Vec<CefSchemeRoute> {
        let mut routes = Vec::new();
        for manifest in manifests {
            let Some((scheme, _)) = manifest.url.split_once("://") else {
                continue;
            };
            if scheme.is_empty()
                || scheme == embedded_scheme
                || matches!(scheme, "http" | "https")
                || routes.iter().any(|r: &CefSchemeRoute| r.scheme == scheme)
            {
                continue;
            }
            let file_scheme = scheme == "file";
            routes.push(CefSchemeRoute {
                scheme: scheme.to_string(),
                host: manifest.asset_host.to_string(),
                default_document: PageManifestOps(manifest).default_document(),
                trusted_ipc: file_scheme,
                extension_free: file_scheme,
                register_handler: file_scheme,
                strip_self_host: scheme == manifest.asset_host,
            });
        }
        routes
    }
}

#[cfg(feature = "host")]
impl bevy::prelude::Plugin for BrowserPlugin {
    fn build(&self, app: &mut bevy::prelude::App) {
        let startup_locale_raw = app
            .world()
            .get_resource::<vmux_ecs::AppearanceState>()
            .map(|appearance| appearance.locale.as_str())
            .unwrap_or("system");
        let startup_locale = vmux_ui::i18n::Locale::requested(Some(startup_locale_raw));
        let startup_accept_language_list = startup_locale.accept_language_list();
        app.add_plugins((
            BrowserSettingsPlugin,
            cef_bridge::CefUiBridgePlugin,
            host::AgentBrowserPlugin,
            vmux_command::CommandBarPlugin,
            BrowserToolPlugin,
            native_bridge::NativeHistoryPlugin,
            platform::BrowserPlatformPlugin,
        ));
        for authority in BridgeOrigin::BUILTIN {
            app.world_mut().spawn(BridgeOrigin(authority));
        }
        let embedded_scheme = compile_time_cef_embedded_scheme().to_string();
        let mut manifests = app.world_mut().query::<&PageManifest>();
        let page_manifests: Vec<PageManifest> = manifests.iter(app.world()).copied().collect();
        let embedded_hosts = CefEmbeddedHosts(
            page_manifests
                .iter()
                .map(cef_bridge::CefUiBridgePlugin::embedded_host)
                .collect(),
        );
        let scheme_routes = Self::scheme_routes(&embedded_scheme, &page_manifests);
        let mut origins = app.world_mut().query::<&BridgeOrigin>();
        let bridge_origins: Vec<String> = origins
            .iter(app.world())
            .map(|origin| origin.0.to_string())
            .collect();
        app.add_plugins(BrowserSchedulePlugin)
            .add_systems(Startup, sync_embedded_page_config)
            .add_message::<bevy_cef::core::prelude::WebviewCommittedNavigationEvent>()
            .add_message::<WebviewLoadCompleted>()
            .add_plugins(vmux_layout::LayoutContractPlugin)
            .add_plugins((
                platform::Host::configure_cef_plugin(CefPlugin {
                    command_line_config: host::CefStartup::command_line(),
                    root_cache_path: host::CefStartup::root_cache_path(),
                    locale: startup_locale.as_str().to_string(),
                    accept_language_list: startup_accept_language_list,
                    embedded_scheme,
                    embedded_hosts,
                    scheme_routes,
                    bridge_origins,
                    ..default()
                }),
                UiIpcEventPlugin::<(
                    HeaderBackRequest,
                    HeaderForwardRequest,
                    HeaderReloadRequest,
                    HeaderStopRequest,
                    HeaderAddressFocusRequest,
                    HeaderPrivacyMaskToggleRequest,
                    SideSheetStackActivateRequest,
                    SideSheetStackCloseRequest,
                    SideSheetStackCreateRequest,
                    SideSheetProjectOpenRequest,
                    SideSheetProjectPageOpenRequest,
                )>::default(),
                UiIpcEventPlugin::<(
                    SideSheetSectionRequest,
                    SideSheetResizeEvent,
                    WindowDragRegionEvent,
                    RemoteRequest,
                    RemotePairingShowRequest,
                    RemotePairingDismissRequest,
                    RemoteCopyEvent,
                    RemoteRevokeRequest,
                )>::default(),
                vmux_layout::LayoutCefPlugin,
            ))
            .add_plugins((
                host_focus::HostFocusPlugin,
                appearance::AppearancePlugin,
                page_life::PageLifePlugin,
                command::CommandPlugin,
                history_swipe::HistorySwipePlugin,
                frame_rate::FrameRatePlugin,
                input::InputPlugin,
                navigation::NavigationPlugin,
                present::PresentPlugin,
                page::PagePlugin,
                page_backend::PageBackendPlugin,
                state::StatePlugin,
                snapshot::SnapshotPlugin,
                scroll::ScrollPlugin,
                window_drag::WindowDragPlugin,
            ));
    }
}

#[cfg(feature = "host")]
fn sync_embedded_page_config(
    manifests: Query<&PageManifest>,
    origins: Query<&BridgeOrigin>,
    config: Option<ResMut<CefEmbeddedPageConfig>>,
) {
    let embedded_scheme = compile_time_cef_embedded_scheme().to_string();
    let page_manifests: Vec<PageManifest> = manifests.iter().copied().collect();
    let embedded_hosts = CefEmbeddedHosts(
        page_manifests
            .iter()
            .map(cef_bridge::CefUiBridgePlugin::embedded_host)
            .collect(),
    );
    let scheme_routes = BrowserPlugin::scheme_routes(&embedded_scheme, &page_manifests);
    let mut bridge_origins = Vec::new();
    for origin in &origins {
        if !bridge_origins.iter().any(|existing| existing == origin.0) {
            bridge_origins.push(origin.0.to_string());
        }
    }
    let next = CefEmbeddedPageConfig::new(embedded_scheme, embedded_hosts)
        .with_scheme_routes(scheme_routes)
        .with_bridge_origins(bridge_origins);
    if let Some(mut current) = config {
        *current = next.clone();
    }
    bevy_cef::core::prelude::try_set_cef_embedded_page_config(next);
}

#[cfg(all(test, feature = "host"))]
mod tests;
