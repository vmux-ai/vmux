use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use bevy_ecs::prelude::{Component, Entity, Resource};
use bevy_math::Vec2;
use cef::{Browser, BrowserHost, Registration, RequestContext};

pub use context::{release_shared_context, set_accept_language_list, set_color_scheme};
pub use input::{
    BACKGROUND_WINDOWLESS_FRAME_RATE, DEFAULT_WINDOWLESS_FRAME_RATE, HIDDEN_WINDOWLESS_FRAME_RATE,
    NativeMouseButtons, NativeMouseMovePresenter, PointerButton, effective_windowless_frame_rate,
    ime_cancel_composition, ime_cancel_composition_for, ime_finish_composition,
    ime_finish_composition_for, make_underlines_for, modifiers_from_mouse_buttons,
    modifiers_from_native_mouse_buttons, native_mouse_move_presenter, resize_browser,
    send_mouse_click, send_mouse_move, send_mouse_wheel, send_native_mouse_move,
    set_all_osr_hidden, set_ime_commit_text, set_ime_commit_text_for, set_ime_composition,
    set_ime_composition_for, set_osr_hidden, set_osr_not_hidden, set_windowless_frame_rate,
    sync_osr_focus_to_active_pane, wake_osr_webview, windowless_frame_interval_from_frame_rate,
    windowless_frame_interval_from_refresh_millihertz,
    windowless_frame_rate_from_refresh_millihertz,
};
pub use ipc::{
    EvalResultEvent, EvalResultSenderInner, bin_ipc_context, can_emit_to, emit_event,
    emit_event_bytes, emit_event_raw_json, evaluate_js_with_result, execute_js, host_emit_ready,
    loading_identity, page_url, request_snapshot, set_bin_ipc_blocked,
};
pub use lifecycle::{
    BrowserSenders, CreateBrowserParams, close_all_browsers, close_browser, close_devtools,
    commit_navigation, create_browser, go_back, go_forward, navigate, reload_all, reload_webview,
    reload_webview_ignore_cache, set_audio_muted, set_control_wake, set_zoom_level, show_devtool,
    stop_loading_webview, zoom_level,
};
pub use windowed::{
    attach_media_overlay, detach_media_overlay, ensure_child_window_key, hide_child_window,
    host_in_child_window, lower_windowed_to_back, nudge_windowed_repaint, raise_windowed_to_front,
    set_agent_badge, set_media_overlay, set_windowed_corner_cover, set_windowed_corner_radius,
    set_windowed_focus, set_windowed_focus_ring, set_windowed_frame, set_windowed_hidden,
    set_windowed_interactive, set_windowed_z_position, try_raise_windowed_to_front,
    windowed_has_native_focus, windowed_view_matches_window, windowed_view_ready,
    windowed_view_state,
};

use crate::browser_process::client_handler::BinIpcContext;
use crate::browser_process::life_span_handler::WebviewPopupSenderInner;
use crate::browser_process::permission_handler::PendingMediaPermissions;
use crate::browser_process::renderer_handler::{
    SharedDeviceScaleFactor, SharedViewSize, TextureWake,
};
use crate::embedded_page::EmbeddedPageEnvConfig;
use crate::platform::active::PlatformSurfaceState;

mod context;
mod devtool_render_handler;
pub mod input;
pub mod ipc;
pub mod lifecycle;
#[cfg(test)]
pub(crate) mod tests;
pub mod windowed;

#[derive(Resource, Clone, Debug, Default)]
pub struct DiskProfileEnvConfig(pub Option<String>);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct AcceptLanguageList(pub String);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorMode {
    Light,
    Dark,
    #[default]
    System,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColorScheme(pub ColorMode);

pub struct WebviewBrowser {
    pub client: Browser,
    pub host: BrowserHost,
    pub size: SharedViewSize,
    pub device_scale: SharedDeviceScaleFactor,
    pub(super) windowless_frame_rate: Cell<i32>,
    pub(super) hidden: Cell<bool>,
    pub(super) last_mouse_move: Cell<Option<(i32, i32, u32, bool)>>,
    pub(super) last_renderer_focus: Cell<Option<bool>>,
    pub(super) windowed: bool,
    pub(super) bin_ipc_context: BinIpcContext,
    pub(super) allow_native_focus: bool,
    pub(super) webview_popup_sender: WebviewPopupSenderInner,
    pub(super) eval_tx: EvalResultSenderInner,
    pub(super) devtools_observer: RefCell<Option<Registration>>,
    pub(super) texture_wake: Option<TextureWake>,
    pub(super) platform: PlatformSurfaceState,
}

#[derive(Default)]
pub struct Browsers {
    pub(super) browsers: HashMap<Entity, WebviewBrowser>,
    pub(super) shared_disk_context: Option<RequestContext>,
    pub(super) color_scheme: ColorMode,
    pub(super) externally_hosted: HashSet<Entity>,
    pub(super) next_bin_ipc_surface_generation: u64,
    pub(super) control_wake: Option<TextureWake>,
    pub(super) embedded_config: Rc<RefCell<EmbeddedPageEnvConfig>>,
    pub(super) permissions: PendingMediaPermissions,
    pub(crate) senders: Option<BrowserSenders>,
}

pub fn new_browsers(
    embedded_config: EmbeddedPageEnvConfig,
    permissions: PendingMediaPermissions,
) -> Browsers {
    Browsers {
        embedded_config: Rc::new(RefCell::new(embedded_config)),
        permissions,
        ..Default::default()
    }
}

pub fn update_browsers_embedded_config(browsers: &Browsers, config: EmbeddedPageEnvConfig) {
    *browsers.embedded_config.borrow_mut() = config;
}

impl Browsers {
    pub fn has_browser(&self, webview: Entity) -> bool {
        self.browsers.contains_key(&webview)
    }

    pub fn is_windowed(&self, webview: &Entity) -> Option<bool> {
        self.browsers.get(webview).map(|browser| browser.windowed)
    }

    pub fn can_emit_to(&self, webview: &Entity) -> bool {
        can_emit_to(self, webview)
    }

    pub fn host_emit_ready(&self, webview: &Entity) -> bool {
        host_emit_ready(self, webview)
    }

    pub fn page_url(&self, webview: &Entity) -> Option<String> {
        page_url(self, webview)
    }

    pub fn set_externally_hosted(&mut self, webview: Entity) {
        self.externally_hosted.insert(webview);
    }

    pub fn unset_externally_hosted(&mut self, webview: Entity) {
        self.externally_hosted.remove(&webview);
    }

    pub fn execute_js(&self, webview: &Entity, script: &str) {
        execute_js(self, webview, script);
    }

    pub fn resize(&self, webview: &Entity, size: Vec2, scale: f32) {
        resize_browser(self, webview, size, scale);
    }

    pub fn set_windowed_hidden(&self, webview: &Entity, hidden: bool) {
        set_windowed_hidden(self, webview, hidden);
    }

    pub fn set_windowed_focus(&self, webview: &Entity, focused: bool) {
        set_windowed_focus(self, webview, focused);
    }

    pub fn windowed_view_ready(&self, webview: &Entity) -> bool {
        windowed_view_ready(self, webview)
    }

    pub fn raise_windowed_to_front(&self, webview: &Entity) {
        raise_windowed_to_front(self, webview);
    }

    pub fn nudge_windowed_repaint(&self, webview: &Entity) -> bool {
        nudge_windowed_repaint(self, webview)
    }

    pub fn detach_media_overlay(&self, webview: &Entity) {
        detach_media_overlay(self, webview);
    }

    pub fn close(&mut self, webview: &Entity) {
        close_browser(self, webview);
    }

    pub fn close_all(&mut self) -> Vec<Entity> {
        close_all_browsers(self)
    }
}
