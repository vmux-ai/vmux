#[cfg(feature = "browser-process")]
use bevy_app::{App, AppExit, Last, Plugin, Update};
#[cfg(feature = "browser-process")]
use bevy_ecs::message::MessageReader;
#[cfg(feature = "browser-process")]
use bevy_ecs::prelude::{Changed, IntoScheduleConfigs, NonSend, NonSendMut, Query, Res};
#[cfg(feature = "browser-process")]
use bevy_ecs::schedule::common_conditions::{on_message, resource_changed};

#[cfg(feature = "browser-process")]
use crate::browser_process::browser_process_handler::EmbeddedConfigSync;
#[cfg(feature = "browser-process")]
use crate::browser_process::browsers::{
    set_accept_language_list, set_color_scheme, update_browsers_embedded_config,
};
#[cfg(feature = "browser-process")]
use crate::browser_process::permission_handler::{
    PendingMediaPermissions, expire_pending_permissions_in, revoke_all_permissions_in,
};
#[cfg(feature = "browser-process")]
use crate::cef_state::WebviewCefStatePlugin;
#[cfg(feature = "browser-process")]
use crate::common::{CustomSchemePlugin, MessageLoopPlugin, WebviewCoreComponentsPlugin};
#[cfg(feature = "browser-process")]
use crate::core::prelude::{
    Browsers, CefAcceptLanguageList, CefColorScheme, CefDiskProfileEnvConfig, CefEmbeddedHosts,
    CefEmbeddedPageEnvConfig, CefExtensions, CefSchemeRoute, CommandLineConfig,
    compile_time_cef_embedded_scheme,
};
#[cfg(feature = "browser-process")]
use crate::cursor_icon::SystemCursorIconPlugin;
#[cfg(feature = "browser-process")]
use crate::loading_state::WebviewLoadingStatePlugin;
#[cfg(feature = "browser-process")]
use crate::mute::AudioMutePlugin;
#[cfg(feature = "browser-process")]
use crate::navigation::NavigationPlugin;
#[cfg(feature = "browser-process")]
use crate::popup_state::WebviewPopupPlugin;
#[cfg(feature = "browser-process")]
use crate::prelude::{CefSystems, IpcPlugin, WebviewPlugin};
#[cfg(feature = "browser-process")]
use crate::renderer_state::WebviewRendererStatePlugin;
#[cfg(feature = "browser-process")]
use vmux_channel::ChannelSender;

#[cfg(feature = "browser-process")]
use crate::zoom::ZoomPlugin;

#[cfg(feature = "browser-process")]
mod browser_process;
#[cfg(feature = "browser-process")]
mod cef_state;
#[cfg(feature = "browser-process")]
mod common;
#[cfg(feature = "browser-process")]
mod cursor_icon;
mod dom_snapshot;
mod embedded_page;
#[cfg(feature = "browser-process")]
mod loading_state;
mod media_raw;
#[cfg(feature = "browser-process")]
mod mute;
#[cfg(feature = "browser-process")]
mod navigation;
mod platform;
#[cfg(feature = "browser-process")]
mod popup_state;
mod render_process;
#[cfg(feature = "browser-process")]
mod renderer_state;
#[cfg(feature = "browser-process")]
mod storage;
mod v8;
#[cfg(feature = "browser-process")]
mod webview;
#[cfg(feature = "browser-process")]
mod webview_wake;
#[cfg(feature = "browser-process")]
mod zoom;

pub mod core {
    pub mod prelude {
        #[cfg(feature = "browser-process")]
        pub use crate::browser_process::{
            BACKGROUND_WINDOWLESS_FRAME_RATE, BinDocumentContextHandler, BinEmitEventHandler,
            BinIpcBlocked, BinIpcContext, BinIpcEpoch, BinIpcEventRaw, BinIpcNavigationRevision,
            BinIpcSurfaceGeneration, BrowserProcessAppBuilder, BrowserProcessHandlerBuilder,
            BrowserSenders, Browsers, CefAcceptLanguageList, CefColorMode, CefColorScheme,
            CefConsoleEvent, CefConsoleSenderInner, CefDiskProfileEnvConfig, CefEvalResultEvent,
            CefEvalResultSenderInner, CefExtensions, CefNetworkEvent, CefNetworkSenderInner,
            CefRequest, CefRequestReceiver, CefRequestSender, CefResponse, CefTransitionCore,
            CefTransitionQualifiers, ClientHandlerBuilder, ClientMessageHandlers,
            CommandLineConfig, ContextMenuHandlerBuilder, CreateBrowserParams,
            DEFAULT_WINDOWLESS_FRAME_RATE, DisplayHandlerBuilder, EmbeddedConfigSync,
            FocusCanceler, HIDDEN_WINDOWLESS_FRAME_RATE, HistorySwipeDirection,
            HistorySwipeHandler, HistorySwipeRaw, IpcEventRaw, JsEmitEventHandler,
            LifeSpanHandlerBuilder, LocalSchemaHandlerBuilder, MediaPermissionRequest,
            MediaPermissionSenderInner, MessageLoopTimer, MessageLoopWake,
            MessageLoopWorkingMaxDelayTimer, MessageLoopWorkingReceiver, NativeMouseButtons,
            NativeMouseMovePresenter, PendingMediaPermissions, PermissionHandlerBuilder,
            PointerButton, RawMediaRequest, RawMediaRequestReceiver, RawMediaRequestSender,
            RenderHandlerBuilder, RequestContextHandlerBuilder, RequestHandlerBuilder, Responser,
            SharedDeviceScaleFactor, SharedViewSize, SnapshotResultHandler, SnapshotResultRaw,
            SystemCursorIconSenderInner, TextureWake, WakeProxy, WebviewBrowser,
            WebviewCefStateEvent, WebviewCefStateSenderInner, WebviewCommittedNavigationEvent,
            WebviewCommittedNavigationSenderInner, WebviewLoadHandlerBuilder,
            WebviewLoadingStateEvent, WebviewLoadingStateSenderInner, WebviewPopupEvent,
            WebviewPopupSenderInner, WebviewRendererTerminatedEvent,
            WebviewRendererTerminatedSenderInner, asset_load_path_from_request_url_with,
            attach_media_overlay, bin_ipc_context, can_emit_to, close_all_browsers, close_browser,
            close_devtools, commit_navigation, create_browser, decode, detach_media_overlay,
            effective_windowless_frame_rate, emit_event, emit_event_bytes, emit_event_raw_json,
            ensure_child_window_key, evaluate_js_with_result, execute_js,
            expire_pending_permissions_in, go_back, go_forward, hide_child_window, host_emit_ready,
            host_in_child_window, ime_cancel_composition, ime_cancel_composition_for,
            ime_finish_composition, ime_finish_composition_for, loading_identity,
            lower_windowed_to_back, make_underlines_for, modifiers_from_mouse_buttons,
            modifiers_from_native_mouse_buttons, native_mouse_move_presenter, navigate,
            new_browsers, nudge_windowed_repaint, page_url, raise_windowed_to_front,
            release_shared_context, reload_all, reload_webview, reload_webview_ignore_cache,
            request_snapshot, resize_browser, resolve_media_permission_in,
            revoke_all_permissions_in, revoke_webview_permissions_in, send_mouse_click,
            send_mouse_move, send_mouse_wheel, send_native_mouse_move, set_accept_language_list,
            set_agent_badge, set_all_osr_hidden, set_audio_muted, set_bin_ipc_blocked,
            set_color_scheme, set_control_wake, set_ime_commit_text, set_ime_commit_text_for,
            set_ime_composition, set_ime_composition_for, set_media_overlay, set_osr_hidden,
            set_osr_not_hidden, set_windowed_corner_cover, set_windowed_corner_radius,
            set_windowed_focus, set_windowed_focus_ring, set_windowed_frame, set_windowed_hidden,
            set_windowed_interactive, set_windowed_z_position, set_windowless_frame_rate,
            set_zoom_level, show_devtool, stop_loading_webview, sync_osr_focus_to_active_pane,
            to_system_cursor_icon, try_raise_windowed_to_front, update_browsers_embedded_config,
            wake_osr_webview, windowed_has_native_focus, windowed_view_matches_window,
            windowed_view_ready, windowed_view_state, windowless_frame_interval_from_frame_rate,
            windowless_frame_interval_from_refresh_millihertz,
            windowless_frame_rate_from_refresh_millihertz, zoom_level,
        };
        pub use crate::dom_snapshot::request_dom_snapshot;
        pub use crate::embedded_page::{
            CefEmbeddedHost, CefEmbeddedHosts, CefEmbeddedPageEnvConfig, CefSchemeRoute,
            EMBEDDED_CONFIG_SWITCH, EXTENSIONS_SWITCH, cef_scheme_flags,
            compile_time_cef_embedded_scheme, embedded_page_host, embedded_page_host_of_with,
            has_embedded_scheme_with, ipc_allowed_browser_with, is_bridge_allowed_origin_with,
            is_trusted_embedded_page_with, url_has_embedded_scheme, url_is_trusted_embedded_page,
        };
        #[cfg(feature = "browser-process")]
        pub use crate::media_raw::{
            MediaAllowlistPermissions, RawMediaResponse, denied_raw_media_response,
        };
        pub use crate::media_raw::{cors_headers, raw_media_mime, raw_media_request};
        pub use crate::platform::active::{
            PlatformCursorHandle, RenderLibraryGuard, debug_chromium_embedded_framework_dir_path,
            debug_chromium_libraries_path, debug_render_process_path, load_cef_render_library,
            render_process_path,
        };
        pub use crate::render_process::app::RenderProcessAppBuilder;
        pub use crate::render_process::execute_render_process;
        pub use crate::render_process::render_process_handler::{
            BIN_IPC_EPOCH_KEY, BIN_IPC_SURFACE_GENERATION_KEY, INIT_SCRIPT_KEY,
            INIT_SCRIPT_URL_KEY, PROCESS_MESSAGE_BIN_DOCUMENT_CONTEXT,
            PROCESS_MESSAGE_BIN_HOST_EMIT, PROCESS_MESSAGE_BIN_IPC_EPOCH,
            PROCESS_MESSAGE_BIN_JS_EMIT, PROCESS_MESSAGE_HISTORY_SWIPE, PROCESS_MESSAGE_HOST_EMIT,
            PROCESS_MESSAGE_JS_EMIT, PROCESS_MESSAGE_SNAPSHOT, PROCESS_MESSAGE_SNAPSHOT_RESULT,
            RenderProcessHandlerBuilder,
        };
        pub use crate::v8::{
            accessor, cef_string_into_string, interceptor, json_to_v8, v8_value_to_json,
        };
    }
}

pub mod prelude {
    #[cfg(feature = "browser-process")]
    pub use crate::core::prelude::{
        BinIpcBlocked, BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers,
        CefAcceptLanguageList, CefColorMode, CefColorScheme, CefConsoleEvent,
        CefDiskProfileEnvConfig, CefEvalResultEvent, CefExtensions, CefNetworkEvent, CefRequest,
        CefRequestReceiver, CefRequestSender, CefResponse, CefTransitionCore,
        CefTransitionQualifiers, CommandLineConfig, MediaPermissionRequest,
        PendingMediaPermissions, PointerButton, Responser, WebviewCefStateEvent,
        WebviewCommittedNavigationEvent, WebviewLoadingStateEvent, WebviewPopupEvent,
        WebviewRendererTerminatedEvent, attach_media_overlay, bin_ipc_context, can_emit_to,
        close_all_browsers, close_browser, close_devtools, commit_navigation, detach_media_overlay,
        effective_windowless_frame_rate, emit_event, emit_event_bytes, emit_event_raw_json,
        ensure_child_window_key, evaluate_js_with_result, execute_js,
        expire_pending_permissions_in, go_back, go_forward, hide_child_window,
        host_in_child_window, ime_cancel_composition, ime_cancel_composition_for,
        ime_finish_composition, ime_finish_composition_for, loading_identity,
        lower_windowed_to_back, native_mouse_move_presenter, navigate, nudge_windowed_repaint,
        page_url, raise_windowed_to_front, reload_all, reload_webview, reload_webview_ignore_cache,
        request_snapshot, resolve_media_permission_in, revoke_all_permissions_in,
        revoke_webview_permissions_in, send_mouse_click, send_mouse_move, send_mouse_wheel,
        send_native_mouse_move, set_accept_language_list, set_agent_badge, set_all_osr_hidden,
        set_audio_muted, set_bin_ipc_blocked, set_color_scheme, set_ime_commit_text,
        set_ime_commit_text_for, set_ime_composition, set_ime_composition_for, set_media_overlay,
        set_osr_hidden, set_osr_not_hidden, set_windowed_corner_cover, set_windowed_corner_radius,
        set_windowed_focus, set_windowed_focus_ring, set_windowed_frame, set_windowed_hidden,
        set_windowed_interactive, set_windowed_z_position, set_windowless_frame_rate,
        set_zoom_level, show_devtool, stop_loading_webview, sync_osr_focus_to_active_pane,
        try_raise_windowed_to_front, wake_osr_webview, windowed_has_native_focus,
        windowed_view_matches_window, windowed_view_ready, windowed_view_state, zoom_level,
    };
    pub use crate::dom_snapshot::request_dom_snapshot;
    pub use crate::embedded_page::{
        CefEmbeddedHost, CefEmbeddedHosts, CefEmbeddedPageEnvConfig, CefSchemeRoute,
        EMBEDDED_CONFIG_SWITCH, EXTENSIONS_SWITCH, cef_scheme_flags,
        compile_time_cef_embedded_scheme, embedded_page_host, embedded_page_host_of_with,
        has_embedded_scheme_with, ipc_allowed_browser_with, is_bridge_allowed_origin_with,
        is_trusted_embedded_page_with, url_has_embedded_scheme, url_is_trusted_embedded_page,
    };
    #[cfg(feature = "browser-process")]
    pub use crate::media_raw::{
        MediaAllowlistPermissions, RawMediaResponse, denied_raw_media_response,
    };
    pub use crate::media_raw::{cors_headers, raw_media_mime, raw_media_request};
    pub use crate::platform::active::{
        PlatformCursorHandle, RenderLibraryGuard, debug_chromium_embedded_framework_dir_path,
        debug_chromium_libraries_path, debug_render_process_path, load_cef_render_library,
        render_process_path,
    };
    pub use crate::render_process::app::RenderProcessAppBuilder;
    pub use crate::render_process::execute_render_process;
    pub use crate::render_process::render_process_handler::{
        BIN_IPC_EPOCH_KEY, BIN_IPC_SURFACE_GENERATION_KEY, INIT_SCRIPT_KEY, INIT_SCRIPT_URL_KEY,
        PROCESS_MESSAGE_BIN_DOCUMENT_CONTEXT, PROCESS_MESSAGE_BIN_HOST_EMIT,
        PROCESS_MESSAGE_BIN_IPC_EPOCH, PROCESS_MESSAGE_BIN_JS_EMIT, PROCESS_MESSAGE_HISTORY_SWIPE,
        PROCESS_MESSAGE_HOST_EMIT, PROCESS_MESSAGE_JS_EMIT, PROCESS_MESSAGE_SNAPSHOT,
        PROCESS_MESSAGE_SNAPSHOT_RESULT, RenderProcessHandlerBuilder,
    };
    pub use crate::v8::{
        accessor, cef_string_into_string, interceptor, json_to_v8, v8_value_to_json,
    };
    #[cfg(feature = "browser-process")]
    pub use crate::{
        CefOsCryptKey, CefOsCryptKeyProvider, CefPlugin, RunOnMainThread,
        cef_state::{
            CefConsoleReceiver, CefConsoleSender, CefEvalResultReceiver, CefEvalResultSender,
            CefNetworkReceiver, CefNetworkSender, MediaPermissionReceiver, MediaPermissionSender,
            WebviewCefStateReceiver, WebviewCefStateSender,
        },
        common::custom_scheme::asset_loader::CefResponseHandle,
        common::custom_scheme::responser::CustomSchemeProxy,
        loading_state::{
            WebviewCommittedNavigationReceiver, WebviewCommittedNavigationSender,
            WebviewLoadingStateReceiver, WebviewLoadingStateSender,
        },
        navigation::{
            RequestGoBack, RequestGoForward, RequestNavigate, RequestReload,
            RequestReloadIgnoreCache,
        },
        popup_state::{WebviewPopupReceiver, WebviewPopupSender},
        renderer_state::{WebviewRendererTerminatedReceiver, WebviewRendererTerminatedSender},
        webview::prelude::{
            AudioMuted, BinHostEmitEvent, BinHostEmitReceipt, BinIpcEventRawChannel,
            BinIpcEventRawSender, BinPayloadEncoder, CefSuppressPointerInput, CefSystems,
            HistorySwipeEventReceiver, HistorySwipeEventSender, HistorySwipeVisualOffset,
            HostEmitEvent, HostWindow, IpcEventRawChannel, IpcPlugin, JsEmitEventPlugin,
            MessageLoopPlugin, PreloadScripts, PrivatePreloadScripts, Receive, RequestCloseDevtool,
            RequestShowDevTool, ResolvedWebviewUri, ShutdownCefState, SnapshotResult,
            SnapshotResultReceiver, SnapshotResultSender, UiEventSystems, WebviewMaxFrameRate,
            WebviewNativeLiquidGlass, WebviewNativeOverlay, WebviewOpaqueWindowedBackground,
            WebviewPlugin, WebviewSize, WebviewSource, WebviewTransparent, WebviewWindowed,
            WebviewWindowedNativeFocus, ZoomLevel, early_exit_if_subprocess,
        },
    };
}

#[cfg(feature = "browser-process")]
pub struct RunOnMainThread;

#[cfg(feature = "browser-process")]
pub struct CefOsCryptKey {
    current: zeroize::Zeroizing<[u8; Self::KEY_LENGTH]>,
}

#[cfg(feature = "browser-process")]
impl CefOsCryptKey {
    pub const KEY_LENGTH: usize = 16;

    pub fn new(current: [u8; Self::KEY_LENGTH]) -> Self {
        Self {
            current: zeroize::Zeroizing::new(current),
        }
    }

    pub fn current(&self) -> &[u8; Self::KEY_LENGTH] {
        &self.current
    }
}

#[cfg(feature = "browser-process")]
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
            os_crypt_key_provider: None,
        }
    }
}

#[cfg(feature = "browser-process")]
impl Plugin for CefPlugin {
    fn build(&self, app: &mut App) {
        let embedded_config = CefEmbeddedPageEnvConfig::new(
            self.embedded_scheme.clone(),
            self.embedded_hosts.clone(),
        )
        .with_scheme_routes(self.scheme_routes.clone())
        .with_bridge_origins(self.bridge_origins.clone());
        let (embedded_config_tx, embedded_config_sync) =
            EmbeddedConfigSync::pair(embedded_config.clone());
        let permissions = PendingMediaPermissions::default();
        app.insert_resource(embedded_config.clone())
            .insert_non_send(embedded_config_tx)
            .insert_non_send(permissions)
            .insert_resource(CefDiskProfileEnvConfig(self.root_cache_path.clone()))
            .add_plugins((
                CustomSchemePlugin,
                MessageLoopPlugin {
                    config: self.command_line_config.clone(),
                    extensions: self.extensions.clone(),
                    root_cache_path: self.root_cache_path.clone(),
                    locale: self.locale.clone(),
                    accept_language_list: self.accept_language_list.clone(),
                    os_crypt_key_provider: self.os_crypt_key_provider,
                    embedded_page_config: embedded_config,
                    embedded_config_sync,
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
            ))
            .add_systems(
                Update,
                (
                    sync_color_scheme.before(CefSystems::CreateAndResize),
                    sync_accept_language.before(CefSystems::CreateAndResize),
                    sync_embedded_page_config
                        .before(CefSystems::CreateAndResize)
                        .run_if(resource_changed::<CefEmbeddedPageEnvConfig>),
                    expire_media_permissions,
                ),
            )
            .add_systems(
                Last,
                revoke_permissions_on_exit
                    .before(CefSystems::Shutdown)
                    .run_if(on_message::<AppExit>),
            );
        app.world_mut().spawn((
            CefAcceptLanguageList(self.accept_language_list.clone()),
            CefColorScheme::default(),
        ));
    }
}

#[cfg(feature = "browser-process")]
fn expire_media_permissions(permissions: NonSend<PendingMediaPermissions>) {
    expire_pending_permissions_in(&permissions);
}

#[cfg(feature = "browser-process")]
fn revoke_permissions_on_exit(
    mut exits: MessageReader<AppExit>,
    permissions: NonSend<PendingMediaPermissions>,
) {
    if exits.read().next().is_some() {
        revoke_all_permissions_in(&permissions);
    }
}

#[cfg(feature = "browser-process")]
fn sync_color_scheme(
    mut browsers: NonSendMut<Browsers>,
    schemes: Query<&CefColorScheme, Changed<CefColorScheme>>,
) {
    if let Some(scheme) = schemes.iter().next() {
        set_color_scheme(&mut browsers, scheme.0);
    }
}

#[cfg(feature = "browser-process")]
fn sync_accept_language(
    mut browsers: NonSendMut<Browsers>,
    languages: Query<&CefAcceptLanguageList, Changed<CefAcceptLanguageList>>,
) {
    if let Some(language) = languages.iter().next() {
        set_accept_language_list(&mut browsers, &language.0);
    }
}

#[cfg(feature = "browser-process")]
fn sync_embedded_page_config(
    browsers: NonSend<Browsers>,
    sync_tx: NonSend<ChannelSender<CefEmbeddedPageEnvConfig>>,
    config: Res<CefEmbeddedPageEnvConfig>,
) {
    update_browsers_embedded_config(&browsers, config.clone());
    let _ = sync_tx.send(config.clone());
}
