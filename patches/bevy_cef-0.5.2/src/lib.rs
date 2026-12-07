#![allow(clippy::all)]

mod cef_state;
mod common;
mod cursor_icon;
mod loading_state;
mod mute;
mod navigation;
mod popup_state;
mod renderer_state;
mod webview;
mod zoom;

use crate::cef_state::WebviewCefStatePlugin;
use crate::common::{CustomSchemePlugin, MessageLoopPlugin, WebviewCoreComponentsPlugin};
use crate::cursor_icon::SystemCursorIconPlugin;
use crate::loading_state::WebviewLoadingStatePlugin;
use crate::mute::AudioMutePlugin;
use crate::popup_state::WebviewPopupPlugin;
use crate::prelude::{CefSystems, IpcPlugin, NavigationPlugin, WebviewPlugin};
use crate::renderer_state::WebviewRendererStatePlugin;
use crate::zoom::ZoomPlugin;
use bevy::prelude::*;
use bevy_cef_core::prelude::{
    CefAcceptLanguageList, CefEmbeddedHosts, CefEmbeddedPageConfig, CefExtensions, CefSchemeRoute,
    CommandLineConfig, MediaAllowlistLease, compile_time_cef_embedded_scheme,
    try_set_cef_embedded_page_config,
};

pub mod prelude {
    pub use crate::{
        CefPlugin, RunOnMainThread, cef_state::*,
        common::custom_scheme::asset_loader::CefResponseHandle, loading_state::*, navigation::*,
        popup_state::*, renderer_state::*, webview::prelude::*,
    };
    pub use bevy_cef_core::prelude::{
        BinIpcBlocked, BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers,
        CefAcceptLanguageList, CefColorMode, CefColorScheme, CefDiskProfileRoot, CefEmbeddedHost,
        CefEmbeddedHosts, CefEmbeddedPageConfig, CefExtensions, CefSchemeRoute, CefTransitionCore,
        CefTransitionQualifiers, CommandLineConfig, MediaAllowlistLease, MediaPermissionRequest,
        PointerButton, WebviewCefStateEvent, WebviewCommittedNavigationEvent,
        WebviewLoadingStateEvent, WebviewPopupEvent, compile_time_cef_embedded_scheme,
        expire_pending_permissions, resolve_media_permission, resolved_cef_embedded_page_config,
        revoke_all_permissions, revoke_webview_permissions, set_media_allowlist,
    };
}

#[derive(Resource)]
struct MediaAllowlistOwner(#[allow(dead_code)] MediaAllowlistLease);

impl Drop for MediaAllowlistOwner {
    fn drop(&mut self) {
        bevy_cef_core::prelude::revoke_all_permissions();
    }
}

pub struct RunOnMainThread;

#[cfg(target_os = "macos")]
pub struct CefOsCryptKey {
    current: zeroize::Zeroizing<[u8; Self::KEY_LENGTH]>,
}

#[cfg(target_os = "macos")]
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

#[cfg(target_os = "macos")]
pub type CefOsCryptKeyProvider = fn() -> Result<CefOsCryptKey, String>;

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

impl Plugin for CefPlugin {
    fn build(&self, app: &mut App) {
        let embedded_config =
            CefEmbeddedPageConfig::new(self.embedded_scheme.clone(), self.embedded_hosts.clone())
                .with_scheme_routes(self.scheme_routes.clone())
                .with_bridge_origins(self.bridge_origins.clone());
        try_set_cef_embedded_page_config(embedded_config.clone());
        app.insert_resource(embedded_config)
            .insert_resource(MediaAllowlistOwner(MediaAllowlistLease::acquire()))
            .insert_resource(bevy_cef_core::prelude::CefDiskProfileRoot(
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
        app.init_resource::<bevy_cef_core::prelude::CefColorScheme>()
            .add_systems(
                Update,
                (
                    sync_color_scheme
                        .before(CefSystems::CreateAndResize)
                        .run_if(resource_changed::<bevy_cef_core::prelude::CefColorScheme>),
                    expire_media_permissions,
                ),
            );
    }
}

fn expire_media_permissions(_main: bevy::ecs::system::NonSendMarker) {
    bevy_cef_core::prelude::expire_pending_permissions();
}

fn sync_color_scheme(
    mut browsers: NonSendMut<bevy_cef_core::prelude::Browsers>,
    scheme: Res<bevy_cef_core::prelude::CefColorScheme>,
) {
    browsers.set_color_scheme(scheme.0);
}
