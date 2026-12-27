#[cfg(feature = "host")]
use appearance::BrowserTheme;
#[cfg(feature = "host")]
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
#[cfg(feature = "host")]
use bevy_math::Vec2;
#[cfg(feature = "host")]
use bevy_transform::prelude::Transform;
#[cfg(feature = "host")]
pub use command::{
    NavigationOperation, NavigationRequest, OpenRequest, ShowDevToolsRequest, ZoomChange,
    ZoomRequest,
};
#[cfg(feature = "host")]
pub use host::AgentBrowserResolve;
#[cfg(feature = "host")]
pub use host_focus::{HostFocusIntent, HostFocusTarget};
#[cfg(feature = "host")]
pub use input::WindowPointerRegions;
#[cfg(feature = "host")]
pub use navigation::OpenHistoryRequest;
#[cfg(feature = "host")]
use platform::BrowserPlatform;
#[cfg(feature = "host")]
pub use popup::{PopupPresented, PopupWebviewsPlugin};
#[cfg(feature = "host")]
pub use schedule::BrowserSchedulePlugin;
#[cfg(feature = "host")]
pub use settings::{
    AutoRejectCookiesSetting, BrowserSettings, BrowserSettingsPlugin, SearchEngineSetting,
};
#[cfg(feature = "tool")]
pub use tool::BrowserToolPlugin;
#[cfg(feature = "host")]
use vmux_cef::core::prelude::{
    CefEmbeddedHost, CefEmbeddedHosts, CefSchemeRoute, CommandLineConfig,
    WebviewCommittedNavigationEvent,
};
#[cfg(feature = "host")]
use vmux_cef::prelude::*;
#[cfg(feature = "host")]
pub use vmux_contract::browser::{
    InfrastructureWebview, PopupBounds, PopupHideRequest, PopupScriptRequest, PopupWebview,
    RetiredInfrastructureWebview, WebviewLoadCompleted,
};
#[cfg(feature = "host")]
use vmux_contract::layout::WindowDragRegionEvent;
#[cfg(feature = "host")]
use vmux_ecs::layout::LayoutContractPlugin;
#[cfg(feature = "host")]
pub use vmux_ecs::layout::surface::{Browser, Loading};
#[cfg(feature = "host")]
use vmux_ecs::{PageMetadata, UiIpcEventPlugin, page::PageManifest};
#[cfg(feature = "host")]
use vmux_flex::prelude::{Node, PositionType, Val, Visibility};
#[cfg(feature = "host")]
pub use vmux_page::webview::{
    DragPointQuery, HostedPageLifecycle, PublishedWindowDragRegions, WindowDragRegion,
    WindowedPageChanged, WindowedPageEdgeContains, WindowedPageFrames, WindowedPagePointQuery,
};
#[cfg(feature = "host")]
use vmux_profile::{Profile, ProfileEnvironment, ProfilePaths};
#[cfg(feature = "host")]
pub use window_drag::WindowDragRegions;

#[vmux_feature::manifest]
pub(crate) struct Feature;

#[cfg(feature = "host")]
mod appearance;
#[cfg(feature = "host")]
mod cef_bridge;
#[cfg(feature = "host")]
mod command;
#[cfg(feature = "host")]
mod frame_rate;
#[cfg(feature = "host")]
mod history_swipe;
#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod host_focus;
#[cfg(feature = "host")]
mod input;
#[cfg(feature = "host")]
mod layout_placement;
#[cfg(feature = "host")]
mod native_history;
#[cfg(feature = "host")]
mod navigation;
#[cfg(feature = "host")]
mod page;
#[cfg(feature = "host")]
mod page_backend;
#[cfg(feature = "host")]
mod page_backend_cef;
#[cfg(feature = "host")]
mod page_console;
#[cfg(feature = "host")]
mod page_eval;
#[cfg(feature = "host")]
mod page_life;
#[cfg(feature = "host")]
mod page_network;
#[cfg(feature = "host")]
mod page_read;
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
mod scheme_proxy;
#[cfg(feature = "host")]
mod scroll;
#[cfg(feature = "host")]
mod settings;
#[cfg(feature = "host")]
mod snapshot;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "host")]
mod targets;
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
#[derive(Bundle)]
pub struct BrowserBundle {
    pub browser: Browser,
    pub windowed: WebviewWindowed,
    pub native_focus: WebviewWindowedNativeFocus,
    pub opaque_background: WebviewOpaqueWindowedBackground,
    pub metadata: PageMetadata,
    pub source: WebviewSource,
    pub resolved_uri: ResolvedWebviewUri,
    pub size: WebviewSize,
    pub transform: Transform,
    pub node: Node,
    pub visibility: Visibility,
}

#[cfg(feature = "host")]
impl From<&str> for BrowserBundle {
    fn from(url: &str) -> Self {
        Self::from((url, url))
    }
}

#[cfg(feature = "host")]
impl From<(&str, &str)> for BrowserBundle {
    fn from((url, title): (&str, &str)) -> Self {
        Self {
            browser: Browser,
            windowed: WebviewWindowed,
            native_focus: WebviewWindowedNativeFocus,
            opaque_background: WebviewOpaqueWindowedBackground,
            metadata: PageMetadata {
                title: title.to_string(),
                url: url.to_string(),
                icon: vmux_api::PageIcon::None,
                bg_color: None,
            },
            source: WebviewSource::from(url),
            resolved_uri: ResolvedWebviewUri(url.to_string()),
            size: WebviewSize(Vec2::new(1280.0, 720.0)),
            transform: Transform::default(),
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..Default::default()
            },
            visibility: Visibility::Visible,
        }
    }
}

#[cfg(feature = "host")]
pub struct BrowserPlugin;

#[cfg(feature = "host")]
impl BrowserPlugin {
    pub(crate) const CEF_SWITCH_VALUES: &[(&'static str, &'static str)] =
        &[("disable-features", "BackForwardCache")];
}

#[cfg(feature = "host")]
struct EmbeddedSchemeRoutes<'a>(&'a str, &'a [PageManifest]);

#[cfg(feature = "host")]
impl From<EmbeddedSchemeRoutes<'_>> for Vec<CefSchemeRoute> {
    fn from(input: EmbeddedSchemeRoutes<'_>) -> Self {
        let mut routes = Vec::new();
        for manifest in input.1 {
            let Some((scheme, _)) = manifest
                .url
                .split_once("://")
                .filter(|(s, _)| !s.is_empty() && *s != input.0 && !matches!(*s, "http" | "https"))
            else {
                continue;
            };
            if routes.iter().any(|r: &CefSchemeRoute| r.scheme == scheme) {
                continue;
            }
            let file_scheme = scheme == "file";
            routes.push(CefSchemeRoute {
                scheme: scheme.to_string(),
                host: manifest.asset_host.to_string(),
                default_document: vmux_ecs::page::PageManifestDocument::from(manifest).0,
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
impl From<&EmbeddedSchemeRoutes<'_>> for CefEmbeddedHosts {
    fn from(input: &EmbeddedSchemeRoutes<'_>) -> Self {
        Self(
            input
                .1
                .iter()
                .map(|m| CefEmbeddedHost {
                    host: m.asset_host.to_string(),
                    default_document: vmux_ecs::page::PageManifestDocument::from(m).0,
                })
                .collect(),
        )
    }
}

#[cfg(feature = "host")]
struct BrowserCommandLine<'a>(&'a [(&'static str, &'static str)]);

#[cfg(feature = "host")]
impl From<BrowserCommandLine<'_>> for CommandLineConfig {
    fn from(input: BrowserCommandLine<'_>) -> Self {
        let switches = Profile::current().cef_keychain_switches().to_vec();
        let mut browser_process_switch_values = Vec::new();
        let profile_env = ProfileEnvironment::current();
        if cfg!(debug_assertions) {
            if let Some(port) = profile_env.remote_debug_port.as_deref()
                && !port.is_empty()
            {
                browser_process_switch_values
                    .push(("remote-debugging-port".to_string(), port.to_string()));
            }
            if let Some(ext) = profile_env.load_extensions.as_deref()
                && !ext.is_empty()
            {
                browser_process_switch_values.push(("load-extension".to_string(), ext.to_string()));
            }
        }
        Self {
            switches,
            switch_values: input.0.to_vec(),
            browser_process_switch_values,
        }
    }
}

#[cfg(feature = "host")]
impl Plugin for BrowserPlugin {
    fn build(&self, app: &mut App) {
        let startup_locale_raw = app
            .world_mut()
            .query::<&vmux_contract::AppearanceState>()
            .iter(app.world())
            .next()
            .map(|appearance| appearance.locale.clone())
            .unwrap_or_else(|| "system".to_string());
        let startup_locale = vmux_ui::i18n::Locale::requested(Some(&startup_locale_raw));
        let startup_accept_language_list = BrowserTheme::accept_language_list(&startup_locale);
        app.add_plugins((
            BrowserSettingsPlugin,
            cef_bridge::CefUiBridgePlugin,
            host::AgentBrowserPlugin,
            BrowserToolPlugin,
            native_history::NativeHistoryPlugin,
            platform::BrowserPlatformPlugin,
            scheme_proxy::SchemeProxyPlugin,
        ));
        for authority in BridgeOrigin::BUILTIN {
            app.world_mut().spawn(BridgeOrigin(authority));
        }
        let embedded_scheme = compile_time_cef_embedded_scheme().to_string();
        let mut manifests = app.world_mut().query::<&PageManifest>();
        let page_manifests: Vec<PageManifest> = manifests.iter(app.world()).copied().collect();
        let embedded = EmbeddedSchemeRoutes(&embedded_scheme, &page_manifests);
        let embedded_hosts = CefEmbeddedHosts::from(&embedded);
        let scheme_routes = Vec::from(embedded);
        let mut origins = app.world_mut().query::<&BridgeOrigin>();
        let bridge_origins: Vec<String> = origins.iter(app.world()).map(|o| o.0.into()).collect();
        app.add_plugins(BrowserSchedulePlugin)
            .add_systems(Startup, sync_embedded_page_config)
            .add_message::<WebviewCommittedNavigationEvent>()
            .add_message::<WebviewLoadCompleted>()
            .add_plugins(LayoutContractPlugin)
            .add_plugins((
                platform::Host::configure_cef_plugin(CefPlugin {
                    command_line_config: CommandLineConfig::from(BrowserCommandLine(
                        Self::CEF_SWITCH_VALUES,
                    )),
                    root_cache_path: ProfilePaths::current().cef_cache(),
                    locale: startup_locale.as_str().to_string(),
                    accept_language_list: startup_accept_language_list,
                    embedded_scheme,
                    embedded_hosts,
                    scheme_routes,
                    bridge_origins,
                    ..Default::default()
                }),
                UiIpcEventPlugin::<(WindowDragRegionEvent,)>::default(),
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
    config: Option<ResMut<CefEmbeddedPageEnvConfig>>,
) {
    let embedded_scheme = compile_time_cef_embedded_scheme().to_string();
    let page_manifests: Vec<PageManifest> = manifests.iter().copied().collect();
    let embedded = EmbeddedSchemeRoutes(&embedded_scheme, &page_manifests);
    let embedded_hosts = CefEmbeddedHosts::from(&embedded);
    let scheme_routes = Vec::from(embedded);
    let mut bridge_origins = Vec::new();
    for origin in &origins {
        if !bridge_origins.iter().any(|existing| existing == origin.0) {
            bridge_origins.push(origin.0.to_string());
        }
    }
    let next = CefEmbeddedPageEnvConfig::new(embedded_scheme, embedded_hosts)
        .with_scheme_routes(scheme_routes)
        .with_bridge_origins(bridge_origins);
    if let Some(mut current) = config {
        *current = next;
    }
}

#[cfg(all(test, feature = "host"))]
mod tests;
