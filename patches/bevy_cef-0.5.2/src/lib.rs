#![allow(clippy::all)]

#[cfg(feature = "browser-process")]
mod browser_process;
#[cfg(all(target_os = "macos", feature = "debug"))]
mod debug;
mod dom_snapshot;
mod render_process;
mod util;

#[cfg(feature = "browser-process")]
mod cef_state;
#[cfg(feature = "browser-process")]
mod common;
#[cfg(feature = "browser-process")]
mod cursor_icon;
#[cfg(feature = "browser-process")]
mod loading_state;
#[cfg(feature = "browser-process")]
mod mute;
#[cfg(feature = "browser-process")]
mod navigation;
#[cfg(feature = "browser-process")]
mod popup_state;
#[cfg(feature = "browser-process")]
mod renderer_state;
#[cfg(feature = "browser-process")]
mod webview;
#[cfg(feature = "browser-process")]
mod zoom;

pub mod core {
    pub mod prelude {
        #[cfg(feature = "browser-process")]
        pub use crate::browser_process::*;
        #[cfg(all(target_os = "macos", feature = "debug"))]
        pub use crate::debug::*;
        pub use crate::dom_snapshot::*;
        pub use crate::render_process::app::*;
        pub use crate::render_process::execute_render_process;
        pub use crate::render_process::render_process_handler::*;
        pub use crate::util::*;
    }
}

pub mod prelude {
    #[cfg(feature = "browser-process")]
    pub use crate::core::prelude::{
        BinIpcBlocked, BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers,
        CefAcceptLanguageList, CefColorMode, CefColorScheme, CefConsoleEvent, CefDiskProfileRoot,
        CefEmbeddedHost, CefEmbeddedHosts, CefEmbeddedPageConfig, CefEvalResultEvent,
        CefExtensions, CefNetworkEvent, CefSchemeRoute, CefTransitionCore, CefTransitionQualifiers,
        CommandLineConfig, MediaAllowlistLease, MediaPermissionRequest, PointerButton,
        WebviewCefStateEvent, WebviewCommittedNavigationEvent, WebviewLoadingStateEvent,
        WebviewPopupEvent, expire_pending_permissions, resolve_media_permission,
        resolved_cef_embedded_page_config, revoke_all_permissions, revoke_webview_permissions,
        set_media_allowlist,
    };
    #[cfg(all(target_os = "macos", feature = "debug"))]
    pub use crate::debug::*;
    pub use crate::dom_snapshot::*;
    pub use crate::render_process::app::*;
    pub use crate::render_process::execute_render_process;
    pub use crate::render_process::render_process_handler::*;
    pub use crate::util::*;
    #[cfg(feature = "browser-process")]
    pub use crate::{
        CefPlugin, RunOnMainThread, cef_state::*,
        common::custom_scheme::asset_loader::CefResponseHandle,
        common::custom_scheme::responser::CustomSchemeProxy, loading_state::*, navigation::*,
        popup_state::*, renderer_state::*, webview::prelude::*,
    };
}

#[cfg(feature = "browser-process")]
use crate::cef_state::WebviewCefStatePlugin;
#[cfg(feature = "browser-process")]
use crate::common::{CustomSchemePlugin, MessageLoopPlugin, WebviewCoreComponentsPlugin};
#[cfg(feature = "browser-process")]
use crate::core::prelude::{
    CefAcceptLanguageList, CefEmbeddedHosts, CefEmbeddedPageConfig, CefExtensions, CefSchemeRoute,
    CommandLineConfig, MediaAllowlistLease, compile_time_cef_embedded_scheme,
    try_set_cef_embedded_page_config,
};
#[cfg(feature = "browser-process")]
use crate::cursor_icon::SystemCursorIconPlugin;
#[cfg(feature = "browser-process")]
use crate::loading_state::WebviewLoadingStatePlugin;
#[cfg(feature = "browser-process")]
use crate::mute::AudioMutePlugin;
#[cfg(feature = "browser-process")]
use crate::popup_state::WebviewPopupPlugin;
#[cfg(feature = "browser-process")]
use crate::prelude::{CefSystems, IpcPlugin, NavigationPlugin, WebviewPlugin};
#[cfg(feature = "browser-process")]
use crate::renderer_state::WebviewRendererStatePlugin;
#[cfg(feature = "browser-process")]
use crate::zoom::ZoomPlugin;
#[cfg(feature = "browser-process")]
use bevy::prelude::*;

#[cfg(feature = "browser-process")]
#[derive(Resource)]
struct MediaAllowlistOwner(#[allow(dead_code)] MediaAllowlistLease);

#[cfg(feature = "browser-process")]
impl Drop for MediaAllowlistOwner {
    fn drop(&mut self) {
        crate::core::prelude::revoke_all_permissions();
    }
}

#[cfg(feature = "browser-process")]
pub struct RunOnMainThread;

#[cfg(all(feature = "browser-process", target_os = "macos"))]
pub struct CefOsCryptKey {
    current: zeroize::Zeroizing<[u8; Self::KEY_LENGTH]>,
}

#[cfg(all(feature = "browser-process", target_os = "macos"))]
impl CefOsCryptKey {
    pub const KEY_LENGTH: usize = 16;

    pub fn new(current: [u8; Self::KEY_LENGTH]) -> Self {
        Self {
            current: zeroize::Zeroizing::new(current),
        }
    }

    pub(crate) fn current(&self) -> &[u8; Self::KEY_LENGTH] {
        &self.current
    }
}

#[cfg(all(feature = "browser-process", target_os = "macos"))]
pub type CefOsCryptKeyProvider = fn() -> Result<CefOsCryptKey, String>;

#[cfg(feature = "browser-process")]
#[derive(Debug, Clone)]
pub struct CefPlugin {
    pub command_line_config: CommandLineConfig,
    pub extensions: CefExtensions,
    pub root_cache_path: Option<String>,
    pub locale: String,
    pub accept_language_list: String,
    pub embedded_scheme: String,
    pub embedded_hosts: CefEmbeddedHosts,
    pub scheme_routes: Vec<CefSchemeRoute>,
    pub bridge_origins: Vec<String>,
    #[cfg(target_os = "macos")]
    pub os_crypt_key_provider: Option<CefOsCryptKeyProvider>,
}

#[cfg(feature = "browser-process")]
impl Default for CefPlugin {
    fn default() -> Self {
        Self {
            command_line_config: CommandLineConfig::default(),
            extensions: CefExtensions::default(),
            root_cache_path: None,
            locale: "en-US".to_string(),
            accept_language_list: "en-US,en;q=0.9".to_string(),
            embedded_scheme: compile_time_cef_embedded_scheme().to_string(),
            embedded_hosts: CefEmbeddedHosts::default(),
            scheme_routes: Vec::new(),
            bridge_origins: Vec::new(),
            #[cfg(target_os = "macos")]
            os_crypt_key_provider: None,
        }
    }
}

#[cfg(feature = "browser-process")]
impl Plugin for CefPlugin {
    fn build(&self, app: &mut App) {
        let embedded_config =
            CefEmbeddedPageConfig::new(self.embedded_scheme.clone(), self.embedded_hosts.clone())
                .with_scheme_routes(self.scheme_routes.clone())
                .with_bridge_origins(self.bridge_origins.clone());
        try_set_cef_embedded_page_config(embedded_config.clone());
        app.insert_resource(embedded_config)
            .insert_resource(MediaAllowlistOwner(MediaAllowlistLease::acquire()))
            .insert_resource(crate::core::prelude::CefDiskProfileRoot(
                self.root_cache_path.clone(),
            ))
            .insert_resource(CefAcceptLanguageList(self.accept_language_list.clone()))
            .add_plugins((
                CustomSchemePlugin,
                MessageLoopPlugin {
                    config: self.command_line_config.clone(),
                    extensions: self.extensions.clone(),
                    root_cache_path: self.root_cache_path.clone(),
                    locale: self.locale.clone(),
                    accept_language_list: self.accept_language_list.clone(),
                    #[cfg(target_os = "macos")]
                    os_crypt_key_provider: self.os_crypt_key_provider,
                },
                WebviewCoreComponentsPlugin,
                WebviewPlugin,
                IpcPlugin,
                SystemCursorIconPlugin,
                WebviewLoadingStatePlugin,
                WebviewCefStatePlugin,
                WebviewPopupPlugin,
                WebviewRendererStatePlugin,
                NavigationPlugin,
                ZoomPlugin,
                AudioMutePlugin,
            ));
        app.init_resource::<crate::core::prelude::CefColorScheme>()
            .add_systems(
                Update,
                (
                    sync_color_scheme
                        .before(CefSystems::CreateAndResize)
                        .run_if(resource_changed::<crate::core::prelude::CefColorScheme>),
                    expire_media_permissions,
                ),
            );
    }
}

#[cfg(feature = "browser-process")]
fn expire_media_permissions(_main: bevy::ecs::system::NonSendMarker) {
    crate::core::prelude::expire_pending_permissions();
}

#[cfg(feature = "browser-process")]
fn sync_color_scheme(
    mut browsers: NonSendMut<crate::core::prelude::Browsers>,
    scheme: Res<crate::core::prelude::CefColorScheme>,
) {
    browsers.set_color_scheme(scheme.0);
}
