#[cfg(feature = "browser-process")]
pub use plugin::CefPlugin;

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
mod navigation;
mod platform;
#[cfg(feature = "browser-process")]
mod plugin;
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
