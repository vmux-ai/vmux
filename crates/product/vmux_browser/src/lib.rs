#![allow(clippy::too_many_arguments, clippy::type_complexity)]

#[cfg(feature = "host")]
use vmux_ecs::page::PageManifestOps;

#[cfg(feature = "host")]
use bevy::{ecs::relationship::Relationship, ecs::system::Commands, prelude::*};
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
pub use host_focus::{HostFocusIntent, HostFocusIntentOps, HostFocusTarget};
#[cfg(feature = "host")]
pub use infrastructure::{
    InfrastructureWebview, PopupWebview, RetiredInfrastructureWebview,
    RetiredInfrastructureWebviewOps,
};
#[cfg(feature = "host")]
pub use input::WindowPointerRegions;
#[cfg(feature = "host")]
pub use native_bridge::NativeBridge;
#[cfg(feature = "host")]
pub use navigation::OpenHistoryRequest;
#[cfg(feature = "host")]
pub use popup::{
    PopupBounds, PopupHideRequest, PopupPresented, PopupScriptRequest, PopupWebviewsPlugin,
};
#[cfg(feature = "host")]
pub use settings::{
    AutoRejectCookiesSetting, BrowserSettings, BrowserSettingsPlugin, SearchEngineSetting,
};
#[cfg(feature = "tool")]
pub use tool::BrowserToolPlugin;
#[cfg(feature = "host")]
use vmux_command::{PendingCommandBarReveal, ReadCommandRequests};
#[cfg(feature = "host")]
use vmux_ecs::{
    PageOpenSet, UiIpcEventPlugin, UiIpcSet,
    page::{PageManifest, PageReady},
};
#[cfg(feature = "host")]
use vmux_layout::PendingWebviewReveal;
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
pub use window_drag::{WindowDragRegion, WindowDragRegions};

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
mod driver;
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
#[cfg(all(feature = "host", not(target_os = "macos")))]
mod platform_fallback;
#[cfg(feature = "host")]
mod popup;
#[cfg(feature = "host")]
mod present;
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
pub struct HostedPageLifecycleOps<'a>(pub &'a HostedPageLifecycle);

#[cfg(feature = "host")]
impl HostedPageLifecycleOps<'_> {
    pub fn painted_after(&self, navigation_revision: u64) -> bool {
        self.0.navigation_revision > navigation_revision
            && self.0.frame_revision_painted >= self.0.navigation_revision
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

    pub fn configure_schedule(app: &mut App) -> &mut App {
        app.configure_sets(
            Update,
            BrowserSystemSet::SyncCefBackend.before(CefSystems::CreateAndResize),
        )
        .add_systems(
            Update,
            sync_cef_backend
                .in_set(BrowserSystemSet::SyncCefBackend)
                .after(PageOpenSet::Fallback)
                .after(BrowserSystemSet::SpawnPopupStacks),
        )
        .configure_sets(
            Update,
            bevy_cef::prelude::UiEventSystems::Flush
                .before(ReadCommandRequests)
                .before(PageOpenSet::ResolveTarget),
        )
        .configure_sets(
            Update,
            CefSystems::CreateAndResize.after(ReadCommandRequests),
        )
    }
}

#[cfg(feature = "host")]
impl bevy::prelude::Plugin for BrowserPlugin {
    fn build(&self, app: &mut bevy::prelude::App) {
        let startup_appearance = vmux_setting::AppearanceSettings::from_disk();
        let startup_locale = appearance::BrowserLocale::requested(&startup_appearance.locale);
        let startup_accept_language_list = startup_locale.accept_language_list();
        app.add_plugins((
            BrowserSettingsPlugin,
            cef_bridge::CefUiBridgePlugin,
            host::AgentBrowserPlugin,
            vmux_command::CommandBarPlugin,
            BrowserToolPlugin,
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
        Self::configure_schedule(app)
            .configure_sets(
                Update,
                UiIpcSet::Dispatch
                    .before(ReadCommandRequests)
                    .before(PageOpenSet::ResolveTarget),
            )
            .add_systems(Startup, sync_embedded_page_config)
            .add_message::<bevy_cef::core::prelude::WebviewCommittedNavigationEvent>()
            .add_message::<WebviewLoadCompleted>()
            .add_plugins(vmux_layout::LayoutContractPlugin)
            .add_plugins((
                CefPlugin {
                    command_line_config: host::CefStartup::command_line(),
                    root_cache_path: host::CefStartup::root_cache_path(),
                    locale: startup_locale.value().to_string(),
                    accept_language_list: startup_accept_language_list,
                    embedded_scheme,
                    embedded_hosts,
                    scheme_routes,
                    bridge_origins,
                    #[cfg(target_os = "macos")]
                    os_crypt_key_provider: host::CefStartup::os_crypt_key_provider(),
                    ..default()
                },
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

#[cfg(feature = "host")]
fn sync_cef_backend(
    browser_entities: Query<Entity, With<Browser>>,
    webviews: Query<
        (Entity, Has<WebviewNativeOverlay>, Has<WebviewWindowed>),
        (With<Browser>, With<WebviewSource>),
    >,
    child_of: Query<&ChildOf>,
    host_windows: Query<&HostWindow>,
    mut browsers: NonSendMut<Browsers>,
    mut commands: Commands,
) {
    let mut moved = Vec::new();
    for entity in &browser_entities {
        let mut current = entity;
        let mut inherited = None;
        while let Ok(parent) = child_of.get(current).map(Relationship::get) {
            if let Ok(host) = host_windows.get(parent) {
                inherited = Some(*host);
                break;
            }
            current = parent;
        }
        let Some(inherited) = inherited else {
            continue;
        };
        if host_windows.get(entity).ok() != Some(&inherited) {
            commands.entity(entity).insert(inherited);
            moved.push(entity);
        }
    }

    let mut recreate = Vec::new();
    for (entity, native_overlay, _) in &webviews {
        let stale_backend = browsers
            .is_windowed(&entity)
            .is_some_and(|windowed| !windowed);
        let stale_overlay = browsers.has_browser(entity) && native_overlay;
        if stale_backend || stale_overlay || moved.contains(&entity) {
            recreate.push(entity);
        }
    }
    for entity in &recreate {
        browsers.close(entity);
    }
    for (entity, native_overlay, windowed) in &webviews {
        let needs_recreate = recreate.contains(&entity);
        let settled = windowed && !native_overlay && !needs_recreate;
        if settled {
            continue;
        }
        let mut entity = commands.entity(entity);
        entity
            .insert(WebviewWindowed)
            .remove::<WebviewNativeOverlay>();
        if needs_recreate {
            entity
                .remove::<PageReady>()
                .remove::<PendingWebviewReveal>()
                .remove::<PendingCommandBarReveal>();
        }
    }
}

#[cfg(all(test, feature = "host"))]
mod tests;
