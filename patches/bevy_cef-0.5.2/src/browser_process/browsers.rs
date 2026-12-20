use crate::browser_process::ClientHandlerBuilder;
use crate::browser_process::client_handler::FocusCanceler;
use crate::browser_process::client_handler::{
    BinDocumentContextHandler, BinEmitEventHandler, BinIpcContext, BinIpcEventRaw,
    HistorySwipeHandler, HistorySwipeRaw, IpcEventRaw, JsEmitEventHandler, SnapshotResultHandler,
    SnapshotResultRaw,
};
use crate::core::prelude::*;
use async_channel::Sender;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
#[cfg(target_os = "macos")]
use cef::Rect;
use cef::{
    Browser, BrowserHost, BrowserSettings, CefString, Client, CompositionUnderline,
    DevToolsMessageObserver, DictionaryValue, ImplBrowser, ImplBrowserHost,
    ImplDevToolsMessageObserver, ImplDictionaryValue, ImplFrame, ImplListValue,
    ImplPreferenceManager, ImplProcessMessage, ImplRequestContext, ImplValue, MouseButtonType,
    ProcessId, Range, Registration, RequestContext, RequestContextSettings, WindowInfo,
    WrapDevToolsMessageObserver, binary_value_create, browser_host_create_browser_sync,
    dictionary_value_create, list_value_create, process_message_create,
    register_scheme_handler_factory, value_create,
};
use cef_dll_sys::{cef_event_flags_t, cef_mouse_button_type_t};
#[allow(deprecated)]
use raw_window_handle::RawWindowHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Once;
use std::time::Duration;

mod devtool_render_handler;

use crate::browser_process::browsers::devtool_render_handler::DevToolRenderHandlerBuilder;
use crate::browser_process::display_handler::{
    CefConsoleSenderInner, DisplayHandlerBuilder, SystemCursorIconSenderInner,
    WebviewCefStateSenderInner,
};
use crate::browser_process::life_span_handler::{LifeSpanHandlerBuilder, WebviewPopupSenderInner};
use crate::browser_process::load_handler::{
    WebviewCommittedNavigationSenderInner, WebviewLoadHandlerBuilder,
    WebviewLoadingStateSenderInner,
};
use crate::browser_process::permission_handler::{
    MediaPermissionSenderInner, PermissionHandlerBuilder,
};
use crate::browser_process::renderer_handler::SharedDeviceScaleFactor;
use crate::browser_process::request_handler::{
    CefNetworkSenderInner, RequestHandlerBuilder, WebviewRendererTerminatedSenderInner,
};

#[derive(Clone, Debug)]
pub struct CefEvalResultEvent {
    pub webview: Entity,
    pub message_id: i32,
    pub success: bool,
    pub result_json: String,
}

pub type CefEvalResultSenderInner = async_channel::Sender<CefEvalResultEvent>;

struct EvalDevToolsObserver {
    object: *mut cef::rc::RcImpl<cef::sys::_cef_dev_tools_message_observer_t, Self>,
    webview: Entity,
    eval_tx: CefEvalResultSenderInner,
    wake: Option<TextureWake>,
}

impl EvalDevToolsObserver {
    fn build(
        webview: Entity,
        eval_tx: CefEvalResultSenderInner,
        wake: Option<TextureWake>,
    ) -> DevToolsMessageObserver {
        DevToolsMessageObserver::new(Self {
            object: core::ptr::null_mut(),
            webview,
            eval_tx,
            wake,
        })
    }
}

impl cef::rc::Rc for EvalDevToolsObserver {
    fn as_base(&self) -> &cef::sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            core::mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for EvalDevToolsObserver {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            <Self as cef::rc::Rc>::add_ref(&rc_impl.interface);
            rc_impl
        };
        Self {
            object,
            webview: self.webview,
            eval_tx: self.eval_tx.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl WrapDevToolsMessageObserver for EvalDevToolsObserver {
    fn wrap_rc(
        &mut self,
        object: *mut cef::rc::RcImpl<cef::sys::_cef_dev_tools_message_observer_t, Self>,
    ) {
        self.object = object;
    }
}

impl ImplDevToolsMessageObserver for EvalDevToolsObserver {
    fn on_dev_tools_method_result(
        &self,
        _browser: Option<&mut Browser>,
        message_id: std::os::raw::c_int,
        success: std::os::raw::c_int,
        result: Option<&[u8]>,
    ) {
        let result_json = result
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default();
        let _ = self.eval_tx.try_send(CefEvalResultEvent {
            webview: self.webview,
            message_id,
            success: success != 0,
            result_json,
        });
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn get_raw(&self) -> *mut cef::sys::_cef_dev_tools_message_observer_t {
        self.object.cast()
    }
}

/// Default CEF [`BrowserSettings::background_color`] ARGB.
/// Opaque white so normal web pages render correctly.
/// UI overlay webviews pass `0x00000000` for transparency.
const CEF_OSR_BACKGROUND_COLOR_ARGB: u32 = 0xFFFFFFFF;
pub const DEFAULT_WINDOWLESS_FRAME_RATE: i32 = 120;
const MAX_CEF_WHEEL_DELTA: f32 = 10_000.0;

/// Frame rate for a visible-but-unfocused host window (another app is focused).
/// CEF keeps painting animations, but at a fraction of the focused rate to cut idle CPU.
pub const BACKGROUND_WINDOWLESS_FRAME_RATE: i32 = 30;

/// Frame rate for a hidden host window. CEF still needs a nonzero rate to keep timers alive.
pub const HIDDEN_WINDOWLESS_FRAME_RATE: i32 = 1;

fn cef_mouse_wheel_event(position: Vec2, delta: Vec2) -> Option<(cef::MouseEvent, i32, i32)> {
    if !position.is_finite() || !delta.is_finite() {
        return None;
    }
    let delta_x = delta.x.clamp(-MAX_CEF_WHEEL_DELTA, MAX_CEF_WHEEL_DELTA) as i32;
    let delta_y = delta.y.clamp(-MAX_CEF_WHEEL_DELTA, MAX_CEF_WHEEL_DELTA) as i32;
    if delta_x == 0 && delta_y == 0 {
        return None;
    }
    Some((
        cef::MouseEvent {
            x: position.x as i32,
            y: position.y as i32,
            modifiers: 0,
        },
        delta_x,
        delta_y,
    ))
}

/// Which mouse button an injected event carries.
///
/// The one name both halves of the boundary agree on: AppKit and winit map into it, CEF reads out
/// of it. CEF's own `MouseButtonType` cannot serve, because a click also needs the modifier flag
/// that says which button is down, and that is a separate enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
}

impl PointerButton {
    fn event_flag(self) -> u32 {
        match self {
            Self::Primary => cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0,
            Self::Secondary => cef_event_flags_t::EVENTFLAG_RIGHT_MOUSE_BUTTON.0,
            Self::Middle => cef_event_flags_t::EVENTFLAG_MIDDLE_MOUSE_BUTTON.0,
        }
    }

    fn cef_button(self) -> MouseButtonType {
        let button = match self {
            Self::Primary => cef_mouse_button_type_t::MBT_LEFT,
            Self::Secondary => cef_mouse_button_type_t::MBT_RIGHT,
            Self::Middle => cef_mouse_button_type_t::MBT_MIDDLE,
        };
        MouseButtonType::from(button)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NativeMouseButtons {
    pub left: bool,
    pub right: bool,
    pub middle: bool,
}

#[derive(Clone)]
pub struct NativeMouseMovePresenter {
    browser_id: i32,
    host: BrowserHost,
}

impl NativeMouseMovePresenter {
    pub fn browser_id(&self) -> i32 {
        self.browser_id
    }

    pub fn send(&self, position: Vec2, buttons: NativeMouseButtons, mouse_leave: bool) {
        let mouse_event = cef::MouseEvent {
            x: position.x as i32,
            y: position.y as i32,
            modifiers: modifiers_from_native_mouse_buttons(buttons),
        };
        self.host
            .send_mouse_move_event(Some(&mouse_event), mouse_leave as _);
    }
}

static REGISTER_GLOBAL_SCHEME_HANDLER_FACTORIES: Once = Once::new();

/// Whether a webview at `uri` must use an extension-free request context.
///
/// User browser extensions are loaded globally via Chromium's `--load-extension` switch
/// into the default profile. Their content scripts can match `file://` — the only internal
/// scheme a content script can match (`<all_urls>` covers `http`/`https`/`file`/`ftp`,
/// never the custom embedded schemes `vmux://`/`cef://`). Routing `file://` webviews (the
/// editor) to a request context that does not carry those extensions stops the content
/// scripts from hijacking the editor's keyboard handling, while extensions keep working on
/// real web pages, which stay on the shared (extension-enabled) context.
fn requires_extension_free_context(uri: &str) -> bool {
    resolved_cef_embedded_page_config().requires_extension_free_context(uri)
}

/// Disk profile root for [`RequestContextSettings::cache_path`], aligned with `CefPlugin::root_cache_path` in the `bevy_cef` crate.
/// Inserted by that plugin; when `bevy_cef_core` is used without it, initialize via `init_resource` (default `None`).
#[derive(Resource, Clone, Debug, Default)]
pub struct CefDiskProfileRoot(pub Option<String>);

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct CefAcceptLanguageList(pub String);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CefColorMode {
    Light,
    Dark,
    #[default]
    System,
}

#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct CefColorScheme(pub CefColorMode);

pub struct WebviewBrowser {
    pub client: Browser,
    pub host: BrowserHost,
    pub size: SharedViewSize,
    pub device_scale: SharedDeviceScaleFactor,
    windowless_frame_rate: Cell<i32>,
    hidden: Cell<bool>,
    last_mouse_move: Cell<Option<(i32, i32, u32, bool)>>,
    /// Last applied windowed (native) frame in points `(x, y, w, h)`. Used to skip redundant
    /// `setFrame`/`was_resized` calls — re-resizing CEF to the same size every frame clears its
    /// surface and leaves it blank until the next real paint.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    last_frame: Cell<Option<(f64, f64, f64, f64)>>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    last_corner_radius: Cell<Option<f64>>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    last_corner_radius_all_corners: Cell<Option<bool>>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    last_focus_ring: Cell<Option<(f64, f64, f64, f64)>>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    last_z_position: Cell<Option<f64>>,
    /// Last value passed to [`Browsers::set_windowed_focus`]. Re-asserting focus every frame
    /// resets the renderer's input state, so only transitions are forwarded.
    last_renderer_focus: Cell<Option<bool>>,
    /// True for native (windowed) browsers. `set_focus(true)` makes a windowed browser's `NSView`
    /// the macOS first responder, stealing keyboard from winit so Bevy shortcuts die.
    ///
    /// A windowed child view receives usable `NSEvent`s, and letting AppKit deliver them is how a
    /// page in a pane types. There used to be an alternative — forwarding keys in over
    /// `send_key_event` — and it was a trap for exactly this kind of browser, because that is a
    /// windowless API and produces no DOM key events. It is gone; AppKit is the only way in now.
    /// See docs/specs/2026-08-08-osr-free-desktop-design.md.
    windowed: bool,
    bin_ipc_context: BinIpcContext,
    allow_native_focus: bool,
    webview_popup_sender: WebviewPopupSenderInner,
    eval_tx: CefEvalResultSenderInner,
    devtools_observer: RefCell<Option<Registration>>,
    texture_wake: Option<TextureWake>,
    #[cfg(target_os = "macos")]
    native_liquid_glass: Option<objc2::rc::Retained<objc2_app_kit::NSGlassEffectView>>,
    #[cfg(target_os = "macos")]
    child_window: std::cell::RefCell<Option<objc2::rc::Retained<objc2_app_kit::NSPanel>>>,
    #[cfg(target_os = "macos")]
    interaction_shield: RefCell<Option<objc2::rc::Retained<objc2_app_kit::NSView>>>,
    #[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
    media_overlay: RefCell<Option<MediaOverlay>>,
    #[cfg(target_os = "macos")]
    corner_cover: RefCell<Option<objc2::rc::Retained<objc2_quartz_core::CAShapeLayer>>>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    last_corner_cover: Cell<Option<(i32, bool, i32, i32, Option<(u8, u8, u8)>)>>,
    /// The agent presence badge (logo avatar) layer on a windowed pane's focus ring.
    #[cfg(target_os = "macos")]
    agent_badge: RefCell<Option<objc2::rc::Retained<objc2_quartz_core::CALayer>>>,
    /// Cached decoded badge image, keyed by agent-kind tag, so it is rebuilt only
    /// when the owning agent changes.
    #[cfg(target_os = "macos")]
    agent_badge_img: RefCell<
        Option<(
            u8,
            objc2_core_foundation::CFRetained<objc2_core_graphics::CGImage>,
        )>,
    >,
    /// Last applied badge `(kind_tag, bounds_w, bounds_h, scale_x100)` to skip
    /// redundant work (scale feeds the badge inset + border width).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    last_badge: Cell<Option<(u8, i32, i32, i32)>>,
}

#[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
struct MediaOverlay {
    view: objc2::rc::Retained<objc2_av_kit::AVPlayerView>,
    player: objc2::rc::Retained<objc2_av_foundation::AVPlayer>,
    path: String,
}

pub struct Browsers {
    browsers: HashMap<Entity, WebviewBrowser>,
    /// Lazily created when [`Self::create_browser`] is called with a non-empty disk profile root.
    /// Shared by all webviews so multiple panes use one cookie store and avoid conflicting contexts on the same path.
    shared_disk_context: Option<RequestContext>,
    color_scheme: CefColorMode,
    /// Webviews whose page is served by some other engine, and which therefore have no entry in
    /// [`Self::browsers`] yet are perfectly able to receive a host event.
    externally_hosted: HashSet<Entity>,
    next_bin_ipc_surface_generation: u64,
    control_wake: Option<TextureWake>,
}

impl Default for Browsers {
    fn default() -> Self {
        Browsers {
            browsers: HashMap::default(),
            shared_disk_context: None,
            color_scheme: CefColorMode::default(),
            externally_hosted: HashSet::default(),
            next_bin_ipc_surface_generation: 0,
            control_wake: None,
        }
    }
}

impl Browsers {
    pub fn set_control_wake(&mut self, wake: Option<TextureWake>) {
        self.control_wake = wake;
    }

    fn effective_control_wake(&self, fallback: Option<TextureWake>) -> Option<TextureWake> {
        self.control_wake.clone().or(fallback)
    }

    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    fn corner_cover_radius(all_corners: bool, radius: f64, width: f64, height: f64) -> Option<f64> {
        if !all_corners || !radius.is_finite() || !width.is_finite() || !height.is_finite() {
            return None;
        }
        if width <= 0.0 || height <= 0.0 || radius <= 0.0 {
            return None;
        }
        let clamped = radius.min(width * 0.5).min(height * 0.5);
        (clamped > 0.0).then_some(clamped)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn create_browser(
        &mut self,
        webview: Entity,
        _uri: &str,
        webview_size: Vec2,
        device_scale_factor: f32,
        requester: Requester,
        ipc_event_sender: Sender<IpcEventRaw>,
        bin_ipc_event_sender: Sender<BinIpcEventRaw>,
        history_swipe_sender: Sender<HistorySwipeRaw>,
        snapshot_result_sender: Sender<SnapshotResultRaw>,
        system_cursor_icon_sender: SystemCursorIconSenderInner,
        webview_loading_state_sender: WebviewLoadingStateSenderInner,
        webview_committed_nav_sender: WebviewCommittedNavigationSenderInner,
        webview_cef_state_sender: WebviewCefStateSenderInner,
        console_sender: CefConsoleSenderInner,
        network_sender: CefNetworkSenderInner,
        eval_sender: CefEvalResultSenderInner,
        media_permission_sender: MediaPermissionSenderInner,
        webview_popup_sender: WebviewPopupSenderInner,
        renderer_terminated_sender: WebviewRendererTerminatedSenderInner,
        texture_wake: Option<TextureWake>,
        initialize_scripts: &[String],
        _window_handle: Option<RawWindowHandle>,
        disk_profile_root: Option<&str>,
        accept_language_list: &str,
        background_color: Option<u32>,
        windowless_frame_rate: i32,
        windowed: bool,
        shared_texture: bool,
        native_liquid_glass: bool,
        allow_native_focus: bool,
        bin_ipc_blocked: bool,
    ) {
        let _ = native_liquid_glass;
        // Only consumed by the macOS windowless window-info below; non-macOS OSR is CPU-only.
        let _ = shared_texture;
        let windowless_frame_rate = normalize_windowless_frame_rate(windowless_frame_rate);
        let size = Rc::new(Cell::new(webview_size));
        let device_scale = Rc::new(Cell::new(device_scale_factor));
        self.next_bin_ipc_surface_generation =
            self.next_bin_ipc_surface_generation.wrapping_add(1).max(1);
        let bin_ipc_context =
            BinIpcContext::new(self.next_bin_ipc_surface_generation, _uri, bin_ipc_blocked);
        let mut client = self.client_handler(
            webview,
            size.clone(),
            device_scale.clone(),
            ipc_event_sender,
            bin_ipc_event_sender,
            history_swipe_sender,
            snapshot_result_sender,
            system_cursor_icon_sender,
            webview_loading_state_sender,
            webview_committed_nav_sender,
            webview_cef_state_sender,
            console_sender,
            network_sender,
            media_permission_sender,
            webview_popup_sender.clone(),
            renderer_terminated_sender,
            texture_wake.clone(),
            !allow_native_focus,
            bin_ipc_context.clone(),
        );

        let control_wake = self.effective_control_wake(texture_wake.clone());
        Self::register_global_scheme_handlers(requester.clone(), control_wake.clone());

        #[allow(unused_assignments)]
        let mut ephemeral_local: Option<RequestContext> = None;
        let color_scheme = self.color_scheme;
        let context_for_browser = match disk_profile_root
            .filter(|s| !s.trim().is_empty())
            .filter(|_| !requires_extension_free_context(_uri))
        {
            Some(root) => {
                if self.shared_disk_context.is_none() {
                    self.ensure_shared_disk_context(
                        requester,
                        root,
                        accept_language_list,
                        control_wake.clone(),
                    );
                } else {
                    let _ = requester;
                }
                self.shared_disk_context.as_mut()
            }
            None => {
                ephemeral_local =
                    Self::ephemeral_request_context(requester, accept_language_list, control_wake);
                ephemeral_local.as_mut()
            }
        };

        let window_info =
            Self::browser_window_info(_window_handle, webview_size, windowed, shared_texture);

        let browser = browser_host_create_browser_sync(
            Some(&window_info),
            Some(&mut client),
            Some(&_uri.into()),
            Some(&BrowserSettings {
                windowless_frame_rate,
                background_color: background_color.unwrap_or(CEF_OSR_BACKGROUND_COLOR_ARGB),
                ..Default::default()
            }),
            Self::create_extra_info(
                initialize_scripts,
                _uri,
                bin_ipc_context.surface_generation(),
                bin_ipc_context.ipc_epoch(),
            )
            .as_mut(),
            context_for_browser,
        )
        .expect("Failed to create browser");
        let host = browser.host().expect("Failed to get browser host");
        Self::apply_emulated_color_scheme(&host, color_scheme);
        let webview_browser = Self::build_webview_browser(
            browser,
            host,
            size,
            device_scale,
            windowless_frame_rate,
            windowed,
            native_liquid_glass,
            bin_ipc_context,
            allow_native_focus,
            webview_popup_sender,
            eval_sender,
            texture_wake,
        );
        self.browsers.insert(webview, webview_browser);
    }

    fn register_global_scheme_handlers(requester: Requester, wake: Option<TextureWake>) {
        REGISTER_GLOBAL_SCHEME_HANDLER_FACTORIES.call_once(move || {
            let cfg = resolved_cef_embedded_page_config();
            let ct = compile_time_cef_embedded_scheme();
            if cfg.scheme != ct {
                bevy::log::warn!(
                    "bevy_cef_core: runtime embedded scheme {:?} != build-time scheme {:?}",
                    cfg.scheme.as_str(),
                    ct
                );
            }
            let emb_scheme = cfg.scheme.clone();
            let mut embedded_factory =
                LocalSchemaHandlerBuilder::build(requester.clone(), wake.clone());
            let ok_embedded = register_scheme_handler_factory(
                Some(&emb_scheme.as_str().into()),
                None,
                Some(&mut embedded_factory),
            );
            assert_eq!(
                ok_embedded, 1,
                "cef_register_scheme_handler_factory(embedded page scheme) failed with code {ok_embedded}"
            );
            for route in &cfg.scheme_routes {
                if !route.register_handler {
                    continue;
                }
                let mut route_factory =
                    LocalSchemaHandlerBuilder::build(requester.clone(), wake.clone());
                let ok_route = register_scheme_handler_factory(
                    Some(&route.scheme.as_str().into()),
                    None,
                    Some(&mut route_factory),
                );
                assert_eq!(
                    ok_route, 1,
                    "cef_register_scheme_handler_factory({}) failed with code {ok_route}",
                    route.scheme
                );
            }
        });
    }

    fn browser_window_info(
        window_handle: Option<RawWindowHandle>,
        webview_size: Vec2,
        windowed: bool,
        shared_texture: bool,
    ) -> WindowInfo {
        let _ = (window_handle, webview_size, windowed, shared_texture);
        #[cfg(target_os = "macos")]
        {
            let parent = match window_handle {
                Some(RawWindowHandle::AppKit(handle)) => handle.ns_view.as_ptr(),
                _ => std::ptr::null_mut(),
            };
            if windowed {
                WindowInfo::default().set_as_child(
                    parent,
                    &Rect {
                        x: 0,
                        y: 0,
                        width: webview_size.x.max(1.0) as i32,
                        height: webview_size.y.max(1.0) as i32,
                    },
                )
            } else {
                WindowInfo {
                    windowless_rendering_enabled: true as _,
                    external_begin_frame_enabled: false as _,
                    parent_view: parent,
                    shared_texture_enabled: shared_texture as _,
                    ..Default::default()
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            WindowInfo {
                windowless_rendering_enabled: true as _,
                external_begin_frame_enabled: false as _,
                #[cfg(target_os = "windows")]
                parent_window: match window_handle {
                    Some(RawWindowHandle::Win32(handle)) => {
                        cef_dll_sys::HWND(handle.hwnd.get() as _)
                    }
                    _ => cef_dll_sys::HWND(std::ptr::null_mut()),
                },
                ..Default::default()
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_webview_browser(
        browser: Browser,
        host: BrowserHost,
        size: SharedViewSize,
        device_scale: SharedDeviceScaleFactor,
        windowless_frame_rate: i32,
        windowed: bool,
        native_liquid_glass: bool,
        bin_ipc_context: BinIpcContext,
        allow_native_focus: bool,
        webview_popup_sender: WebviewPopupSenderInner,
        eval_tx: CefEvalResultSenderInner,
        texture_wake: Option<TextureWake>,
    ) -> WebviewBrowser {
        let _ = native_liquid_glass;
        if !windowed {
            host.was_hidden(0);
        }
        #[cfg(target_os = "macos")]
        if windowed {
            use objc2_app_kit::NSView;
            let handle = host.window_handle();
            if !handle.is_null() {
                let view: &NSView = unsafe { &*handle.cast::<NSView>() };
                view.setHidden(true);
            }
        }
        #[cfg(target_os = "macos")]
        let native_liquid_glass =
            (windowed && native_liquid_glass).then(|| Self::create_native_liquid_glass(&host));
        #[cfg(target_os = "macos")]
        let native_liquid_glass = native_liquid_glass.flatten();
        WebviewBrowser {
            #[cfg(target_os = "macos")]
            child_window: std::cell::RefCell::new(None),
            #[cfg(target_os = "macos")]
            interaction_shield: RefCell::new(None),
            host,
            client: browser,
            size,
            device_scale,
            windowless_frame_rate: Cell::new(windowless_frame_rate),
            hidden: Cell::new(windowed),
            last_mouse_move: Cell::new(None),
            last_frame: Cell::new(None),
            last_corner_radius: Cell::new(None),
            last_corner_radius_all_corners: Cell::new(None),
            last_focus_ring: Cell::new(None),
            last_z_position: Cell::new(None),
            last_renderer_focus: Cell::new(None),
            windowed,
            bin_ipc_context,
            allow_native_focus,
            webview_popup_sender,
            eval_tx,
            devtools_observer: RefCell::new(None),
            texture_wake,
            #[cfg(target_os = "macos")]
            native_liquid_glass,
            #[cfg(target_os = "macos")]
            #[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
            media_overlay: RefCell::new(None),
            #[cfg(target_os = "macos")]
            corner_cover: RefCell::new(None),
            last_corner_cover: Cell::new(None),
            #[cfg(target_os = "macos")]
            agent_badge: RefCell::new(None),
            #[cfg(target_os = "macos")]
            agent_badge_img: RefCell::new(None),
            last_badge: Cell::new(None),
        }
    }

    /// Returns `true` if [`Self::create_browser`] has already succeeded for this webview entity.
    #[inline]
    pub fn has_browser(&self, webview: Entity) -> bool {
        self.browsers.contains_key(&webview)
    }

    pub fn bin_ipc_context(&self, webview: &Entity) -> Option<(u64, u64, u64)> {
        let context = &self.browsers.get(webview)?.bin_ipc_context;
        Some((
            context.surface_generation(),
            context.navigation_revision(),
            context.ipc_epoch(),
        ))
    }

    pub fn loading_identity(&self, webview: &Entity) -> Option<(u64, u64)> {
        let context = &self.browsers.get(webview)?.bin_ipc_context;
        Some((context.surface_generation(), context.navigation_epoch()))
    }

    pub fn set_bin_ipc_blocked(&self, webview: &Entity, blocked: bool) {
        if let Some(browser) = self.browsers.get(webview) {
            browser.bin_ipc_context.set_blocked(blocked);
            if let Some(mut message) =
                process_message_create(Some(&PROCESS_MESSAGE_BIN_IPC_EPOCH.into()))
                && let Some(arguments) = message.argument_list()
                && let Some(frame) = browser.client.main_frame()
            {
                arguments.set_string(
                    0,
                    Some(
                        &browser
                            .bin_ipc_context
                            .ipc_epoch()
                            .to_string()
                            .as_str()
                            .into(),
                    ),
                );
                frame.send_process_message(
                    ProcessId::from(cef_dll_sys::cef_process_id_t::PID_RENDERER),
                    Some(&mut message),
                );
            }
        }
    }

    #[inline]
    pub fn is_windowed(&self, webview: &Entity) -> Option<bool> {
        self.browsers.get(webview).map(|browser| browser.windowed)
    }

    #[cfg(target_os = "macos")]
    pub fn windowed_view_ready(&self, webview: &Entity) -> bool {
        self.browsers
            .get(webview)
            .is_some_and(|browser| browser.windowed && !browser.host.window_handle().is_null())
    }

    #[cfg(not(target_os = "macos"))]
    pub fn windowed_view_ready(&self, webview: &Entity) -> bool {
        self.browsers
            .get(webview)
            .is_some_and(|browser| browser.windowed)
    }

    #[cfg(target_os = "macos")]
    pub fn windowed_view_state(&self, webview: &Entity) -> Option<String> {
        use objc2::ClassType;
        use objc2_app_kit::NSView;

        let browser = self.browsers.get(webview)?;
        if !browser.windowed {
            return None;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return Some("handle=null".into());
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let target = browser
            .native_liquid_glass
            .as_ref()
            .map(|glass| glass.as_super())
            .unwrap_or(view);
        let frame = target.frame();
        let bounds = target.bounds();
        let z = target.layer().map(|layer| layer.zPosition());
        let window = target.window();
        let window_state = window
            .as_ref()
            .map(|window| {
                format!(
                    "ptr={:p},visible={},key={},main={}",
                    &**window,
                    window.isVisible(),
                    window.isKeyWindow(),
                    window.isMainWindow()
                )
            })
            .unwrap_or_else(|| "none".into());
        let parent = unsafe { target.superview() };
        let mut sibling_state = String::new();
        let parent_state = parent
            .as_ref()
            .map(|parent| {
                let subviews = parent.subviews();
                for index in 0..subviews.count() {
                    let sibling = subviews.objectAtIndex(index);
                    let sibling_z = sibling.layer().map(|layer| layer.zPosition());
                    sibling_state.push_str(&format!(
                        " {index}:{:p}:hidden={}:z={sibling_z:?}",
                        &*sibling,
                        sibling.isHidden()
                    ));
                }
                format!(
                    "ptr={:p},hidden={},flipped={},subviews={}",
                    &**parent,
                    parent.isHidden(),
                    parent.isFlipped(),
                    subviews.count()
                )
            })
            .unwrap_or_else(|| "none".into());
        Some(format!(
            "cache_hidden={},view={:p},target={:p},hidden={},frame={:?},bounds={:?},z={z:?},window=[{window_state}],parent=[{parent_state}],siblings=[{sibling_state}]",
            browser.hidden.get(),
            view,
            target,
            target.isHidden(),
            frame,
            bounds
        ))
    }

    pub fn commit_navigation(
        &self,
        webview: &Entity,
        url: &str,
        navigation_epoch: Option<u64>,
    ) -> Option<(u64, u64)> {
        let context = &self.browsers.get(webview)?.bin_ipc_context;
        if navigation_epoch.is_some_and(|epoch| epoch != context.navigation_epoch()) {
            return None;
        }
        Some((context.surface_generation(), context.commit(url)))
    }

    #[cfg(not(target_os = "macos"))]
    pub fn windowed_view_state(&self, _: &Entity) -> Option<String> {
        None
    }

    /// `true` when [`Self::emit_event`] can send (main frame exists). If this is `false`,
    /// [`Self::emit_event`] is a no-op — callers must not treat the payload as delivered.
    #[inline]
    pub fn host_emit_ready(&self, webview: &Entity) -> bool {
        self.browsers
            .get(webview)
            .is_some_and(|b| b.client.main_frame().is_some())
    }

    /// `true` when a host event aimed at `webview` will reach a page.
    ///
    /// Callers used to spell this `has_browser(e) && host_emit_ready(&e)`, which quietly assumed
    /// CEF was the only thing that could be showing a page. It is not: a webview handed to another
    /// engine has no [`WebviewBrowser`] and still receives, so the question has to be asked by
    /// name rather than reconstructed from CEF's bookkeeping at every call site.
    #[inline]
    pub fn can_emit_to(&self, webview: &Entity) -> bool {
        self.externally_hosted.contains(webview) || self.host_emit_ready(webview)
    }

    pub fn page_url(&self, webview: &Entity) -> Option<String> {
        let browser = self.browsers.get(webview)?;
        let frame = browser.client.main_frame()?;
        Some(frame.url().into_string())
    }

    /// Declare that `webview`'s page is served by another engine.
    ///
    /// Only affects [`Self::can_emit_to`]. Everything else CEF owns stays false for this entity,
    /// so input forwarding, sizing and teardown correctly do nothing.
    pub fn set_externally_hosted(&mut self, webview: Entity) {
        self.externally_hosted.insert(webview);
    }

    pub fn unset_externally_hosted(&mut self, webview: Entity) {
        self.externally_hosted.remove(&webview);
    }

    /// `WasHidden` for a windowed browser is driven by its native view, not by OSR bookkeeping.
    /// Applying it here hides the `RenderWidgetHost`, which keeps presenting its last composited
    /// frame — so the view still looks alive — while silently dropping all input.
    #[inline]
    pub fn set_osr_not_hidden(&self, webview: &Entity) {
        if let Some(b) = self.browsers.get(webview) {
            if b.windowed {
                return;
            }
            if b.hidden.replace(false) {
                b.host.was_hidden(0);
                b.host.invalidate(cef::PaintElementType::VIEW);
            }
        }
    }

    pub fn wake_osr_webview(&self, webview: &Entity) {
        if let Some(browser) = self.browsers.get(webview)
            && !browser.windowed
        {
            if browser.hidden.replace(false) {
                browser.host.was_hidden(0);
            }
            browser.host.set_focus(true as _);
            browser.host.invalidate(cef::PaintElementType::VIEW);
        }
    }

    #[inline]
    pub fn set_osr_hidden(&self, webview: &Entity) {
        if let Some(b) = self.browsers.get(webview) {
            if b.windowed {
                return;
            }
            if !b.hidden.replace(true) {
                b.host.was_hidden(1);
            }
        }
    }

    pub fn set_all_osr_hidden(&self) {
        for browser in self.browsers.values() {
            if browser.windowed {
                continue;
            }
            if !browser.hidden.replace(true) {
                browser.host.was_hidden(1);
            }
            browser.host.set_focus(false as _);
        }
    }

    pub fn set_windowless_frame_rate(&self, webview: &Entity, frame_rate: i32) {
        let frame_rate = normalize_windowless_frame_rate(frame_rate);
        if let Some(browser) = self.browsers.get(webview)
            && browser.windowless_frame_rate.replace(frame_rate) != frame_rate
        {
            browser.host.set_windowless_frame_rate(frame_rate);
        }
    }

    pub fn effective_windowless_frame_rate(monitor_rate: i32, visible: bool, focused: bool) -> i32 {
        let monitor_rate = normalize_windowless_frame_rate(monitor_rate);
        if !visible {
            HIDDEN_WINDOWLESS_FRAME_RATE
        } else if !focused {
            BACKGROUND_WINDOWLESS_FRAME_RATE.min(monitor_rate)
        } else {
            monitor_rate
        }
    }

    /// Align CEF focus with the tiled pane that has keyboard target / `Active` in the host app.
    ///
    /// Windowless (OSR) browsers may not composite visible frames until the host calls
    /// `CefBrowserHost::set_focus`; without this, the active pane can stay stuck until the first
    /// mouse click or move.
    ///
    /// `auxiliary_osr_focus` is for **additional** visible webviews that must keep compositing
    /// while another pane is active (e.g. a history split next to the main browser). Which surface
    /// the keyboard reaches is decided by AppKit first responder, not by CEF `set_focus`.
    ///
    /// Chromium ties **clipboard shortcuts** (⌘C / ⌘V / …) to the browser that last received
    /// `set_focus(true)`. We therefore focus each auxiliary in order (so they can composite), then
    /// focus **`active` again last** so the main pane owns OSR focus for copy/paste.
    pub fn sync_osr_focus_to_active_pane(
        &self,
        active: Option<Entity>,
        auxiliary_osr_focus: &[Entity],
    ) {
        for browser in self.browsers.values() {
            if !browser.windowed {
                browser.host.set_focus(false as _);
            }
        }
        if let Some(a) = active
            && let Some(browser) = self.browsers.get(&a)
            && !browser.windowed
        {
            browser.host.set_focus(true as _);
        }
        for &h in auxiliary_osr_focus {
            if let Some(browser) = self.browsers.get(&h)
                && !browser.windowed
            {
                browser.host.set_focus(true as _);
            }
        }
        if let Some(a) = active
            && let Some(browser) = self.browsers.get(&a)
            && !browser.windowed
        {
            browser.host.set_focus(true as _);
        }
    }

    pub fn send_mouse_move<'a>(
        &self,
        webview: &Entity,
        buttons: impl IntoIterator<Item = &'a MouseButton>,
        position: Vec2,
        mouse_leave: bool,
    ) {
        // Route by webview entity. Requiring `focused_frame()` drops all input until CEF already
        // has focus — so the first click never reaches `set_focus`.
        if let Some(browser) = self.browsers.get(webview) {
            let modifiers = modifiers_from_mouse_buttons(buttons);
            let mouse_event = cef::MouseEvent {
                x: position.x as i32,
                y: position.y as i32,
                modifiers,
            };
            let signature = (mouse_event.x, mouse_event.y, modifiers, mouse_leave);
            if browser.last_mouse_move.replace(Some(signature)) == Some(signature) {
                return;
            }
            browser
                .host
                .send_mouse_move_event(Some(&mouse_event), mouse_leave as _);
        }
    }

    pub fn send_native_mouse_move(
        &self,
        webview: &Entity,
        buttons: NativeMouseButtons,
        position: Vec2,
        mouse_leave: bool,
    ) {
        if let Some(browser) = self.browsers.get(webview) {
            let modifiers = modifiers_from_native_mouse_buttons(buttons);
            let mouse_event = cef::MouseEvent {
                x: position.x as i32,
                y: position.y as i32,
                modifiers,
            };
            let signature = (mouse_event.x, mouse_event.y, modifiers, mouse_leave);
            if browser.last_mouse_move.replace(Some(signature)) == Some(signature) {
                return;
            }
            browser
                .host
                .send_mouse_move_event(Some(&mouse_event), mouse_leave as _);
        }
    }

    pub fn native_mouse_move_presenter(
        &self,
        webview: &Entity,
    ) -> Option<NativeMouseMovePresenter> {
        let browser = self.browsers.get(webview)?;
        (!browser.windowed).then(|| NativeMouseMovePresenter {
            browser_id: browser.client.identifier(),
            host: browser.host.clone(),
        })
    }

    pub fn send_mouse_click(
        &self,
        webview: &Entity,
        position: Vec2,
        button: PointerButton,
        mouse_up: bool,
    ) {
        if let Some(browser) = self.browsers.get(webview) {
            let mouse_event = cef::MouseEvent {
                x: position.x as i32,
                y: position.y as i32,
                modifiers: button.event_flag() as _,
            };
            if !browser.windowed {
                browser.host.set_focus(true as _);
            }
            browser.host.send_mouse_click_event(
                Some(&mouse_event),
                button.cef_button(),
                mouse_up as _,
                1,
            );
        }
    }

    /// [`SendMouseWheelEvent`](https://cef-builds.spotifycdn.com/docs/106.1/classCefBrowserHost.html#acd5d057bd5230baa9a94b7853ba755f7)
    pub fn send_mouse_wheel(&self, webview: &Entity, position: Vec2, delta: Vec2) {
        if let Some(browser) = self.browsers.get(webview)
            && let Some((mouse_event, delta_x, delta_y)) = cef_mouse_wheel_event(position, delta)
        {
            browser
                .host
                .send_mouse_wheel_event(Some(&mouse_event), delta_x, delta_y);
        }
    }

    /// Returns whether a native windowed browser owns the macOS first responder.
    #[cfg(target_os = "macos")]
    pub fn windowed_has_native_focus(&self, webview: &Entity) -> Option<bool> {
        use objc2_app_kit::NSView;

        let browser = self.browsers.get(webview)?;
        if !browser.windowed || !browser.allow_native_focus {
            return None;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return Some(false);
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let Some(window) = view.window() else {
            return Some(false);
        };
        let Some(responder) = window.firstResponder() else {
            return Some(false);
        };
        let Some(responder_view) = responder.downcast_ref::<NSView>() else {
            return Some(false);
        };
        Some(core::ptr::eq(responder_view, view) || responder_view.isDescendantOf(view))
    }

    /// Returns no native focus state on platforms without AppKit windowed views.
    #[cfg(not(target_os = "macos"))]
    pub fn windowed_has_native_focus(&self, _: &Entity) -> Option<bool> {
        None
    }

    pub fn set_windowed_focus(&self, webview: &Entity, focused: bool) {
        if let Some(browser) = self.browsers.get(webview)
            && browser.windowed
            && browser.allow_native_focus
        {
            #[cfg(target_os = "macos")]
            {
                use objc2_app_kit::{NSResponder, NSView};

                let handle = browser.host.window_handle();
                if !handle.is_null() {
                    let view: &NSView = unsafe { &*handle.cast::<NSView>() };
                    if let Some(window) = view.window() {
                        let owns_focus = window.firstResponder().is_some_and(|responder| {
                            responder
                                .downcast_ref::<NSView>()
                                .is_some_and(|responder_view| {
                                    core::ptr::eq(responder_view, view)
                                        || responder_view.isDescendantOf(view)
                                })
                        });
                        if focused && !owns_focus {
                            let responder: &NSResponder = view;
                            let _ = window.makeFirstResponder(Some(responder));
                        } else if !focused && owns_focus {
                            let _ = window.makeFirstResponder(None::<&NSResponder>);
                        }
                    }
                }
            }
            // Re-asserting focus every frame resets the renderer's input state, so only forward
            // transitions.
            if browser.last_renderer_focus.replace(Some(focused)) != Some(focused) {
                browser.host.set_focus(focused as _);
            }
        }
    }

    pub fn emit_event(&self, webview: &Entity, id: impl Into<String>, event: &serde_json::Value) {
        if let Some(mut process_message) =
            process_message_create(Some(&PROCESS_MESSAGE_HOST_EMIT.into()))
            && let Some(argument_list) = process_message.argument_list()
            && let Some(browser) = self.browsers.get(webview)
            && let Some(frame) = browser.client.main_frame()
            && let Some((token, ipc_epoch)) = browser.bin_ipc_context.current_authority()
            && crate::util::is_trusted_embedded_page(&frame.url().into_string())
        {
            argument_list.set_string(0, Some(&id.into().as_str().into()));
            argument_list.set_string(1, Some(&event.to_string().as_str().into()));
            argument_list.set_string(2, Some(&token.as_str().into()));
            argument_list.set_string(3, Some(&ipc_epoch.to_string().as_str().into()));
            frame.send_process_message(
                ProcessId::from(cef_dll_sys::cef_process_id_t::PID_RENDERER),
                Some(&mut process_message),
            );
        };
    }

    /// Same as [`Self::emit_event`] but passes JSON already serialized (avoids parse + stringify for large payloads).
    pub fn emit_event_raw_json(&self, webview: &Entity, id: impl Into<String>, json_body: &str) {
        if let Some(mut process_message) =
            process_message_create(Some(&PROCESS_MESSAGE_HOST_EMIT.into()))
            && let Some(argument_list) = process_message.argument_list()
            && let Some(browser) = self.browsers.get(webview)
            && let Some(frame) = browser.client.main_frame()
            && let Some((token, ipc_epoch)) = browser.bin_ipc_context.current_authority()
            && crate::util::is_trusted_embedded_page(&frame.url().into_string())
        {
            argument_list.set_string(0, Some(&id.into().as_str().into()));
            argument_list.set_string(1, Some(&json_body.into()));
            argument_list.set_string(2, Some(&token.as_str().into()));
            argument_list.set_string(3, Some(&ipc_epoch.to_string().as_str().into()));
            frame.send_process_message(
                ProcessId::from(cef_dll_sys::cef_process_id_t::PID_RENDERER),
                Some(&mut process_message),
            );
        };
    }

    pub fn request_snapshot(&self, webview: &Entity, request_id: &str) -> bool {
        if let Some(mut process_message) =
            process_message_create(Some(&PROCESS_MESSAGE_SNAPSHOT.into()))
            && let Some(argument_list) = process_message.argument_list()
            && let Some(browser) = self.browsers.get(webview)
            && let Some(frame) = browser.client.main_frame()
        {
            argument_list.set_string(0, Some(&request_id.into()));
            frame.send_process_message(
                ProcessId::from(cef_dll_sys::cef_process_id_t::PID_RENDERER),
                Some(&mut process_message),
            );
            true
        } else {
            false
        }
    }

    #[allow(dead_code)]
    pub fn emit_event_bytes(
        &self,
        webview: &Entity,
        id: impl Into<String>,
        payload: &[u8],
        authority: (u64, u64, u64),
    ) -> bool {
        if let Some(mut process_message) =
            process_message_create(Some(&PROCESS_MESSAGE_BIN_HOST_EMIT.into()))
            && let Some(argument_list) = process_message.argument_list()
            && let Some(browser) = self.browsers.get(webview)
            && let Some(frame) = browser.client.main_frame()
            && let Some(token) =
                browser
                    .bin_ipc_context
                    .authority_token(authority.0, authority.1, authority.2)
            && crate::util::is_trusted_embedded_page(&frame.url().into_string())
        {
            argument_list.set_string(0, Some(&id.into().as_str().into()));
            // CEF's BinaryValue rejects zero-length data. For unit-shaped payloads
            // we send only the id; the receiver (handle_bin_listen_message) treats
            // a missing binary arg as Vec::new().
            if !payload.is_empty()
                && let Some(mut binary) = binary_value_create(Some(payload))
            {
                argument_list.set_binary(1, Some(&mut binary));
            }
            argument_list.set_string(2, Some(&token.as_str().into()));
            argument_list.set_string(3, Some(&authority.2.to_string().as_str().into()));
            frame.send_process_message(
                ProcessId::from(cef_dll_sys::cef_process_id_t::PID_RENDERER),
                Some(&mut process_message),
            );
            return true;
        }
        false
    }

    pub fn resize(&self, webview: &Entity, size: Vec2, device_scale_factor: f32) {
        if let Some(browser) = self.browsers.get(webview) {
            if browser.size.get() == size && browser.device_scale.get() == device_scale_factor {
                return;
            }
            browser.size.set(size);
            browser.device_scale.set(device_scale_factor);
            browser.host.notify_screen_info_changed();
            browser.host.was_resized();
        }
    }

    /// Play `file_path` through a native macOS `AVPlayer` overlay filling the whole
    /// webview (used by the full media view). AVFoundation decodes H.264/HEVC that
    /// this codec-less CEF build cannot. Idempotent for the same path.
    #[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
    pub fn attach_media_overlay(&self, webview: &Entity, file_path: &str) {
        self.upsert_media_overlay(webview, file_path, None);
    }

    #[cfg(not(all(target_os = "macos", feature = "native-video-overlay")))]
    pub fn attach_media_overlay(&self, _webview: &Entity, _file_path: &str) {}

    /// Play `file_path` through a native `AVPlayer` overlay positioned over a
    /// sub-rect of the webview (CSS px, viewport-relative top-left) — used by the
    /// dir-browser preview pane. Repositions in place when the path is unchanged.
    #[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
    pub fn set_media_overlay(&self, webview: &Entity, file_path: &str, rect: (f32, f32, f32, f32)) {
        self.upsert_media_overlay(webview, file_path, Some(rect));
    }

    #[cfg(not(all(target_os = "macos", feature = "native-video-overlay")))]
    pub fn set_media_overlay(
        &self,
        _webview: &Entity,
        _file_path: &str,
        _rect: (f32, f32, f32, f32),
    ) {
    }

    #[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
    fn upsert_media_overlay(
        &self,
        webview: &Entity,
        file_path: &str,
        rect: Option<(f32, f32, f32, f32)>,
    ) {
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        if let Some(overlay) = browser.media_overlay.borrow().as_ref()
            && overlay.path == file_path
        {
            if let Some(rect) = rect {
                Self::position_overlay(&browser.host, &overlay.view, rect);
            }
            return;
        }
        if let Some(old) = browser.media_overlay.borrow_mut().take() {
            let view: &objc2_app_kit::NSView = &old.view;
            view.removeFromSuperview();
            unsafe { old.player.pause() };
        }
        if let Some(overlay) = Self::build_media_overlay(&browser.host, file_path, rect) {
            *browser.media_overlay.borrow_mut() = Some(overlay);
        }
    }

    /// Remove the native media overlay from a webview, if present.
    #[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
    pub fn detach_media_overlay(&self, webview: &Entity) {
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        if let Some(overlay) = browser.media_overlay.borrow_mut().take() {
            let view: &objc2_app_kit::NSView = &overlay.view;
            view.removeFromSuperview();
            unsafe { overlay.player.pause() };
        }
    }

    #[cfg(not(all(target_os = "macos", feature = "native-video-overlay")))]
    pub fn detach_media_overlay(&self, _webview: &Entity) {}

    /// Convert a webview-relative rect (CSS px, top-left origin) into the CEF view's
    /// AppKit frame, accounting for the view's flipped-ness. `None` fills the view.
    #[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
    fn overlay_frame(
        cef_view: &objc2_app_kit::NSView,
        rect: Option<(f32, f32, f32, f32)>,
    ) -> objc2_foundation::NSRect {
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        let Some((x, y, w, h)) = rect else {
            return cef_view.bounds();
        };
        let (x, y, w, h) = (x as f64, y as f64, w as f64, h as f64);
        let oy = if cef_view.isFlipped() {
            y
        } else {
            cef_view.bounds().size.height - y - h
        };
        NSRect::new(NSPoint::new(x, oy), NSSize::new(w, h))
    }

    #[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
    fn position_overlay(
        host: &BrowserHost,
        view: &objc2_av_kit::AVPlayerView,
        rect: (f32, f32, f32, f32),
    ) {
        let handle = host.window_handle();
        if handle.is_null() {
            return;
        }
        let cef_view: &objc2_app_kit::NSView = unsafe { &*handle.cast::<objc2_app_kit::NSView>() };
        let nsview: &objc2_app_kit::NSView = view;
        nsview.setFrame(Self::overlay_frame(cef_view, Some(rect)));
    }

    #[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
    fn build_media_overlay(
        host: &BrowserHost,
        file_path: &str,
        rect: Option<(f32, f32, f32, f32)>,
    ) -> Option<MediaOverlay> {
        use objc2::MainThreadMarker;
        use objc2_app_kit::{NSAutoresizingMaskOptions, NSView};
        use objc2_av_foundation::AVPlayer;
        use objc2_av_kit::AVPlayerView;
        use objc2_foundation::{NSString, NSURL};

        let mtm = MainThreadMarker::new()?;
        let handle = host.window_handle();
        if handle.is_null() {
            return None;
        }
        let cef_view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let url = NSURL::fileURLWithPath(&NSString::from_str(file_path));
        let player = unsafe { AVPlayer::playerWithURL(&url, mtm) };
        let player_view = unsafe { AVPlayerView::new(mtm) };
        unsafe { player_view.setPlayer(Some(&player)) };
        let view: &NSView = &player_view;
        view.setFrame(Self::overlay_frame(cef_view, rect));
        if rect.is_none() {
            view.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
        }
        cef_view.addSubview(view);
        unsafe { player.play() };
        Some(MediaOverlay {
            view: player_view,
            player,
            path: file_path.to_string(),
        })
    }

    #[cfg(target_os = "macos")]
    fn create_native_liquid_glass(
        host: &BrowserHost,
    ) -> Option<objc2::rc::Retained<objc2_app_kit::NSGlassEffectView>> {
        use objc2::{ClassType, MainThreadMarker, runtime::AnyClass};
        use objc2_app_kit::{
            NSColor, NSGlassEffectView, NSGlassEffectViewStyle, NSView, NSWindowOrderingMode,
        };
        if AnyClass::get(c"NSGlassEffectView").is_none() {
            return None;
        }
        let mtm = MainThreadMarker::new()?;
        let handle = host.window_handle();
        if handle.is_null() {
            return None;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let clear_color = NSColor::clearColor();
        Self::make_view_tree_transparent(view, &clear_color);
        let Some(parent) = (unsafe { view.superview() }) else {
            return None;
        };
        let frame = view.frame();
        let hidden = view.isHidden();
        let glass = NSGlassEffectView::new(mtm);
        glass.setStyle(NSGlassEffectViewStyle::Clear);
        glass.setTintColor(Some(&NSColor::clearColor()));
        let glass_view: &NSView = glass.as_super();
        Self::make_view_tree_transparent(glass_view, &clear_color);
        glass_view.setFrame(frame);
        glass_view.setHidden(hidden);
        parent.addSubview_positioned_relativeTo(
            glass_view,
            NSWindowOrderingMode::Above,
            Some(view),
        );
        view.removeFromSuperview();
        glass.setContentView(Some(view));
        view.setFrame(glass_view.bounds());
        Some(glass)
    }

    #[cfg(target_os = "macos")]
    fn make_view_tree_transparent(
        view: &objc2_app_kit::NSView,
        clear_color: &objc2_app_kit::NSColor,
    ) {
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            Self::make_layer_tree_transparent(&layer, clear_color);
        }
        let subviews = view.subviews();
        for i in 0..subviews.count() {
            let child = subviews.objectAtIndex(i);
            Self::make_view_tree_transparent(&child, clear_color);
        }
    }

    #[cfg(target_os = "macos")]
    fn make_layer_tree_transparent(
        layer: &objc2_quartz_core::CALayer,
        clear_color: &objc2_app_kit::NSColor,
    ) {
        layer.setOpaque(false);
        layer.setBackgroundColor(Some(&clear_color.CGColor()));
        let Some(sublayers) = (unsafe { layer.sublayers() }) else {
            return;
        };
        for i in 0..sublayers.count() {
            let child = sublayers.objectAtIndex(i);
            Self::make_layer_tree_transparent(&child, clear_color);
        }
    }

    #[cfg(target_os = "macos")]
    fn refresh_windowed_transparency(browser: &WebviewBrowser, view: &objc2_app_kit::NSView) {
        use objc2::ClassType;
        if browser.native_liquid_glass.is_none() {
            return;
        }
        let clear_color = objc2_app_kit::NSColor::clearColor();
        Self::make_view_tree_transparent(view, &clear_color);
        if let Some(glass_view) = browser
            .native_liquid_glass
            .as_ref()
            .map(|glass| glass.as_super())
        {
            Self::make_view_tree_transparent(glass_view, &clear_color);
        }
    }

    #[cfg(target_os = "macos")]
    fn apply_view_tree_corner_radius(view: &objc2_app_kit::NSView, radius: f64, all_corners: bool) {
        use objc2_quartz_core::CACornerMask;
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            let all = CACornerMask::LayerMinXMinYCorner
                | CACornerMask::LayerMaxXMinYCorner
                | CACornerMask::LayerMinXMaxYCorner
                | CACornerMask::LayerMaxXMaxYCorner;
            let bottom = CACornerMask::LayerMinXMinYCorner | CACornerMask::LayerMaxXMinYCorner;
            layer.setCornerRadius(radius);
            layer.setMasksToBounds(true);
            layer.setMaskedCorners(if all_corners { all } else { bottom });
        }
    }

    #[cfg(target_os = "macos")]
    fn update_corner_cover(
        browser: &WebviewBrowser,
        view: &objc2_app_kit::NSView,
        radius: f64,
        all_corners: bool,
        color: Option<&objc2_app_kit::NSColor>,
        color_key: Option<(u8, u8, u8)>,
    ) {
        use objc2_core_graphics::CGMutablePath;
        use objc2_quartz_core::{CAShapeLayer, kCAFillRuleEvenOdd};
        view.setWantsLayer(true);
        let Some(layer) = view.layer() else {
            return;
        };
        let bounds = layer.bounds();
        let clamped_radius =
            Self::corner_cover_radius(all_corners, radius, bounds.size.width, bounds.size.height);
        let want_cover = clamped_radius.is_some();
        let key = (
            clamped_radius.unwrap_or(0.0).round() as i32,
            all_corners,
            bounds.size.width.round() as i32,
            bounds.size.height.round() as i32,
            color_key,
        );
        if browser.last_corner_cover.get() == Some(key)
            && browser.corner_cover.borrow().is_some() == want_cover
        {
            return;
        }
        browser.last_corner_cover.set(Some(key));
        let Some(clamped_radius) = clamped_radius else {
            if let Some(cover) = browser.corner_cover.borrow_mut().take() {
                cover.removeFromSuperlayer();
            }
            return;
        };
        let existing = browser.corner_cover.borrow().clone();
        let cover = match existing {
            Some(c) => c,
            None => {
                let c = CAShapeLayer::new();
                c.setZPosition(1.0);
                unsafe { c.setFillRule(kCAFillRuleEvenOdd) };
                *browser.corner_cover.borrow_mut() = Some(c.clone());
                c
            }
        };
        if let Some(color) = color {
            cover.setFillColor(Some(&color.CGColor()));
        }
        cover.setFrame(bounds);
        let path = CGMutablePath::new();
        unsafe {
            CGMutablePath::add_rect(Some(&path), std::ptr::null(), bounds);
            CGMutablePath::add_rounded_rect(
                Some(&path),
                std::ptr::null(),
                bounds,
                clamped_radius,
                clamped_radius,
            );
        }
        cover.setPath(Some(&path));
        layer.addSublayer(&cover);
    }

    #[cfg(target_os = "macos")]
    pub fn set_windowed_corner_cover(
        &self,
        webview: &Entity,
        radius_px: f32,
        scale: f32,
        all_corners: bool,
        color_rgb: [f32; 3],
    ) {
        use objc2_app_kit::{NSColor, NSView};
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        let s = (scale as f64).max(1.0e-6);
        let radius = (radius_px as f64 / s).max(0.0);
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let r = color_rgb[0].clamp(0.0, 1.0) as f64;
        let g = color_rgb[1].clamp(0.0, 1.0) as f64;
        let b = color_rgb[2].clamp(0.0, 1.0) as f64;
        let color_key = Some((
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8,
        ));
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0);
        Self::update_corner_cover(browser, view, radius, all_corners, Some(&color), color_key);
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_windowed_corner_cover(&self, _: &Entity, _: f32, _: f32, _: bool, _: [f32; 3]) {}

    #[cfg(target_os = "macos")]
    fn windowed_frame_should_apply(
        last_frame: Option<(f64, f64, f64, f64)>,
        target: (f64, f64, f64, f64),
        actual: (f64, f64, f64, f64),
    ) -> bool {
        if last_frame != Some(target) {
            return true;
        }
        const EPS: f64 = 1.0;
        (actual.0 - target.0).abs() > EPS
            || (actual.1 - target.1).abs() > EPS
            || (actual.2 - target.2).abs() > EPS
            || (actual.3 - target.3).abs() > EPS
    }

    #[cfg(target_os = "macos")]
    pub fn set_windowed_frame(
        &self,
        webview: &Entity,
        left_px: f32,
        top_px: f32,
        w_px: f32,
        h_px: f32,
        scale: f32,
    ) {
        use objc2::ClassType;
        use objc2_app_kit::{NSAutoresizingMaskOptions, NSView};
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let s = (scale as f64).max(1.0e-6);
        let w = w_px as f64 / s;
        let h = h_px as f64 / s;
        let x = left_px as f64 / s;
        let glass_view = browser
            .native_liquid_glass
            .as_ref()
            .map(|glass| glass.as_super());
        let parent = glass_view
            .and_then(|glass_view| unsafe { glass_view.superview() })
            .or_else(|| unsafe { view.superview() });
        // winit's content view is flipped (origin top-left, y-down) — match Bevy UI's top_px
        // directly. Only fall back to the AppKit y-up flip if the parent is not flipped.
        let flipped = parent.as_ref().is_some_and(|p| p.isFlipped());
        let y = if flipped {
            top_px as f64 / s
        } else {
            let parent_h = parent
                .as_ref()
                .map(|p| p.bounds().size.height)
                .unwrap_or(0.0);
            (parent_h - top_px as f64 / s - h).max(0.0)
        };
        let frame = (x, y, w, h);
        let actual = if let Some(glass_view) = glass_view {
            glass_view.frame()
        } else {
            view.frame()
        };
        let actual_frame = (
            actual.origin.x,
            actual.origin.y,
            actual.size.width,
            actual.size.height,
        );
        Self::refresh_windowed_transparency(browser, view);
        if !Self::windowed_frame_should_apply(browser.last_frame.get(), frame, actual_frame) {
            return;
        }
        browser.last_frame.set(Some(frame));
        let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
        if let Some(glass_view) = glass_view {
            glass_view.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
            glass_view.setFrame(rect);
            view.setFrame(glass_view.bounds());
        } else {
            view.setAutoresizingMask(NSAutoresizingMaskOptions::empty());
            view.setFrame(rect);
        }
        Self::refresh_windowed_transparency(browser, view);
        browser.host.was_resized();
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_windowed_frame(&self, _: &Entity, _: f32, _: f32, _: f32, _: f32, _: f32) {}

    #[cfg(target_os = "macos")]
    pub fn set_windowed_corner_radius(
        &self,
        webview: &Entity,
        radius_px: f32,
        scale: f32,
        all_corners: bool,
    ) {
        use objc2::ClassType;
        use objc2_app_kit::NSView;
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        let s = (scale as f64).max(1.0e-6);
        let radius = (radius_px as f64 / s).max(0.0);
        if browser.last_corner_radius.get() == Some(radius)
            && browser.last_corner_radius_all_corners.get() == Some(all_corners)
        {
            return;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        browser.last_corner_radius.set(Some(radius));
        browser
            .last_corner_radius_all_corners
            .set(Some(all_corners));
        if let Some(glass) = &browser.native_liquid_glass {
            Self::apply_view_tree_corner_radius(glass.as_super(), radius, all_corners);
        }
        Self::apply_view_tree_corner_radius(view, radius, all_corners);
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_windowed_corner_radius(&self, _: &Entity, _: f32, _: f32, _: bool) {}

    #[cfg(target_os = "macos")]
    pub fn set_windowed_focus_ring(
        &self,
        webview: &Entity,
        width_px: f32,
        scale: f32,
        color_rgb: [f32; 3],
    ) {
        use objc2_app_kit::{NSColor, NSView};
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        let s = (scale as f64).max(1.0e-6);
        let width = (width_px as f64 / s).max(0.0);
        let r = color_rgb[0].clamp(0.0, 1.0) as f64;
        let g = color_rgb[1].clamp(0.0, 1.0) as f64;
        let b = color_rgb[2].clamp(0.0, 1.0) as f64;
        let state = Some((width, r, g, b));
        if browser.last_focus_ring.get() == state {
            return;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        view.setWantsLayer(true);
        let Some(layer) = view.layer() else {
            return;
        };
        browser.last_focus_ring.set(state);
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0);
        layer.setBorderWidth(width);
        layer.setBorderColor(Some(&color.CGColor()));
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_windowed_focus_ring(&self, _: &Entity, _: f32, _: f32, _: [f32; 3]) {}

    /// Decode premultiplied RGBA pixels into a `CGImage` for use as layer contents.
    #[cfg(target_os = "macos")]
    fn cgimage_from_premultiplied_rgba(
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Option<objc2_core_foundation::CFRetained<objc2_core_graphics::CGImage>> {
        use objc2_core_graphics::{
            CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImageAlphaInfo,
        };
        use std::ffi::c_void;
        let (w, h) = (width as usize, height as usize);
        let bytes_per_row = w * 4;
        if w == 0 || h == 0 || rgba.len() < bytes_per_row * h {
            return None;
        }
        let mut buf = rgba.to_vec();
        let color_space = CGColorSpace::new_device_rgb()?;
        let ctx = unsafe {
            CGBitmapContextCreate(
                buf.as_mut_ptr() as *mut c_void,
                w,
                h,
                8,
                bytes_per_row,
                Some(&color_space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }?;
        let img = CGBitmapContextCreateImage(Some(&ctx));
        drop(ctx);
        img
    }

    /// Draw (or clear) the agent presence badge — a brand-colored circle bearing
    /// the agent's product logo — at the top-right corner of a windowed pane,
    /// sitting on its focus ring. `badge` is `(premultiplied_rgba, w, h, brand_rgb,
    /// kind_tag)`; `None` removes the badge. The decoded image is cached per
    /// `kind_tag`, and the whole call early-returns when nothing changed.
    #[cfg(target_os = "macos")]
    pub fn set_agent_badge(
        &self,
        webview: &Entity,
        scale: f32,
        badge: Option<(&[u8], u32, u32, [f32; 3], u8)>,
    ) {
        use objc2_app_kit::{NSColor, NSView};
        use objc2_foundation::{NSPoint, NSRect, NSSize};
        use objc2_quartz_core::CALayer;
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        view.setWantsLayer(true);
        let Some(layer) = view.layer() else {
            return;
        };

        let Some((rgba, img_w, img_h, brand, tag)) = badge else {
            if browser.last_badge.get().is_some() {
                if let Some(b) = browser.agent_badge.borrow_mut().take() {
                    b.removeFromSuperlayer();
                }
                *browser.agent_badge_img.borrow_mut() = None;
                browser.last_badge.set(None);
            }
            return;
        };

        let bounds = layer.bounds();
        let key = (
            tag,
            bounds.size.width.round() as i32,
            bounds.size.height.round() as i32,
            (scale * 100.0).round() as i32,
        );
        if browser.last_badge.get() == Some(key) && browser.agent_badge.borrow().is_some() {
            return;
        }
        browser.last_badge.set(Some(key));

        let need_img = !matches!(&*browser.agent_badge_img.borrow(), Some((t, _)) if *t == tag);
        if need_img {
            let Some(cg) = Self::cgimage_from_premultiplied_rgba(rgba, img_w, img_h) else {
                return;
            };
            *browser.agent_badge_img.borrow_mut() = Some((tag, cg));
        }
        let img = browser.agent_badge_img.borrow();
        let Some((_, cg)) = img.as_ref() else {
            return;
        };

        let s = (scale as f64).max(1.0e-6);
        let size = 24.0_f64.min(bounds.size.width.min(bounds.size.height) * 0.5);
        let inset = 8.0 / s;
        let frame = NSRect::new(
            NSPoint::new(
                bounds.size.width - size - inset,
                bounds.size.height - size - inset,
            ),
            NSSize::new(size, size),
        );

        let existing = browser.agent_badge.borrow().clone();
        let badge_layer = match existing {
            Some(b) => b,
            None => {
                let b = CALayer::new();
                b.setZPosition(2.0);
                b.setMasksToBounds(true);
                *browser.agent_badge.borrow_mut() = Some(b.clone());
                b
            }
        };
        badge_layer.setFrame(frame);
        badge_layer.setCornerRadius(size / 2.0);
        let bg = NSColor::colorWithSRGBRed_green_blue_alpha(
            brand[0].clamp(0.0, 1.0) as f64,
            brand[1].clamp(0.0, 1.0) as f64,
            brand[2].clamp(0.0, 1.0) as f64,
            1.0,
        );
        badge_layer.setBackgroundColor(Some(&bg.CGColor()));
        badge_layer.setBorderWidth(1.5 / s);
        let white = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 1.0);
        badge_layer.setBorderColor(Some(&white.CGColor()));
        let cg_ref: &objc2_core_graphics::CGImage = cg;
        let cg_obj: &objc2::runtime::AnyObject = unsafe { &*core::ptr::from_ref(cg_ref).cast() };
        unsafe { badge_layer.setContents(Some(cg_obj)) };
        layer.addSublayer(&badge_layer);
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_agent_badge(&self, _: &Entity, _: f32, _: Option<(&[u8], u32, u32, [f32; 3], u8)>) {}

    #[cfg(target_os = "macos")]
    pub fn set_windowed_hidden(&self, webview: &Entity, hidden: bool) {
        use objc2::ClassType;
        use objc2_app_kit::NSView;
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        if browser.hidden.get() == hidden {
            return;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        if let Some(glass) = &browser.native_liquid_glass {
            glass.as_super().setHidden(hidden);
        }
        view.setHidden(hidden);
        browser.hidden.set(hidden);
        if let Some(child) = browser.child_window.borrow().clone() {
            if hidden {
                child.orderOut(None);
            } else if !child.isVisible() {
                child.orderFront(None);
            }
        }
        browser.host.was_hidden(hidden as _);
        if !hidden {
            browser.host.was_resized();
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_windowed_hidden(&self, _: &Entity, _: bool) {}

    #[cfg(target_os = "macos")]
    pub fn set_windowed_interactive(&self, webview: &Entity, interactive: bool) {
        use objc2::{MainThreadMarker, MainThreadOnly};
        use objc2_app_kit::{NSAutoresizingMaskOptions, NSView};

        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        if !browser.windowed {
            return;
        }
        if interactive {
            if let Some(shield) = browser.interaction_shield.borrow_mut().take() {
                shield.removeFromSuperview();
            }
            return;
        }
        self.set_windowed_focus(webview, false);
        if browser.interaction_shield.borrow().is_some() {
            return;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let shield = NSView::initWithFrame(NSView::alloc(mtm), view.bounds());
        shield.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        view.addSubview(&shield);
        *browser.interaction_shield.borrow_mut() = Some(shield);
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_windowed_interactive(&self, _: &Entity, _: bool) {}

    /// Move a windowed browser's native view to the front of its siblings.
    ///
    /// `addSubview:positioned:relativeTo:` removes and re-inserts the view, which drops the
    /// compositor surface Chromium is drawing into and silently clears first responder. Callers
    /// run this every frame, so it must no-op when the view is already frontmost.
    #[cfg(target_os = "macos")]
    /// Re-host a windowed browser's view in a chromeless child `NSWindow`.
    ///
    /// Chromium keeps painting and keeps receiving DOM input from a child window, verified
    /// 2026-08-08 — see `docs/specs/2026-08-08-osr-free-desktop-design.md`. This is what a floating
    /// surface needs: a child window can be transparent, carries a real shadow, and is not clipped
    /// by the parent's bounds, none of which a sibling view offers.
    ///
    /// The window must be titled with a hidden titlebar rather than borderless — `canBecomeKey` is
    /// false for a borderless window, so it never takes keyboard focus.
    ///
    /// `x`/`y` are in the parent window's content coordinates, top-left origin, logical points.
    #[cfg(target_os = "macos")]
    pub fn host_in_child_window(
        &self,
        webview: &Entity,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> bool {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSView;
        use objc2_foundation::{NSPoint, NSRect, NSSize};

        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let Some(browser) = self.browsers.get(webview) else {
            return false;
        };
        if !browser.windowed {
            return false;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return false;
        }
        let cef_view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let existing = browser.child_window.borrow().clone();
        // Once the view has been reparented, `cef_view.window()` is the child — using it as the
        // frame of reference would offset the child by `x`/`y` again on every call and walk it off
        // the screen. The real parent is the one the child was attached to.
        let parent_window = match existing.as_ref() {
            Some(child) => child.parentWindow(),
            None => cef_view.window(),
        };
        let Some(parent_window) = parent_window else {
            return false;
        };
        let child = match existing {
            Some(window) => window,
            None => {
                let window = Self::create_floating_panel(&parent_window, mtm, width, height);
                *browser.child_window.borrow_mut() = Some(window.clone());
                window
            }
        };

        // Parent content coordinates are top-left origin; NSWindow frames are screen coordinates
        // with a bottom-left origin.
        let parent_frame = parent_window.frame();
        let content_height = parent_window
            .contentView()
            .map(|view| view.frame().size.height)
            .unwrap_or(parent_frame.size.height);
        let origin = NSPoint::new(
            parent_frame.origin.x + x,
            parent_frame.origin.y + (content_height - y - height),
        );
        let target_frame = NSRect::new(origin, NSSize::new(width, height));
        let current = child.frame();
        let moved = (current.origin.x - target_frame.origin.x).abs() > 0.5
            || (current.origin.y - target_frame.origin.y).abs() > 0.5
            || (current.size.width - target_frame.size.width).abs() > 0.5
            || (current.size.height - target_frame.size.height).abs() > 0.5;
        if moved {
            child.setFrame_display(target_frame, true);
        }

        Self::attach_cef_view_to_child_window(&child, cef_view);
        true
    }

    #[cfg(target_os = "macos")]
    fn floating_surface_panel_class() -> &'static objc2::runtime::AnyClass {
        use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
        use objc2::{ClassType, sel};
        use objc2_app_kit::NSPanel;

        static CLASS: std::sync::OnceLock<&'static AnyClass> = std::sync::OnceLock::new();
        CLASS.get_or_init(|| {
            if let Some(existing) = AnyClass::get(c"VmuxFloatingSurfacePanel") {
                return existing;
            }
            let mut builder = ClassBuilder::new(c"VmuxFloatingSurfacePanel", NSPanel::class())
                .expect("register VmuxFloatingSurfacePanel");
            extern "C" fn can_become_key_window(_: *const AnyObject, _: Sel) -> Bool {
                Bool::YES
            }
            extern "C" fn can_become_main_window(_: *const AnyObject, _: Sel) -> Bool {
                Bool::NO
            }
            unsafe {
                builder.add_method(
                    sel!(canBecomeKeyWindow),
                    can_become_key_window as extern "C" fn(*const AnyObject, Sel) -> Bool,
                );
                builder.add_method(
                    sel!(canBecomeMainWindow),
                    can_become_main_window as extern "C" fn(*const AnyObject, Sel) -> Bool,
                );
            }
            builder.register()
        })
    }

    #[cfg(target_os = "macos")]
    fn create_floating_panel(
        parent_window: &objc2_app_kit::NSWindow,
        _mtm: objc2::MainThreadMarker,
        width: f64,
        height: f64,
    ) -> objc2::rc::Retained<objc2_app_kit::NSPanel> {
        use objc2_app_kit::{
            NSBackingStoreType, NSColor, NSPanel, NSWindowCollectionBehavior, NSWindowOrderingMode,
            NSWindowStyleMask,
        };
        use objc2_foundation::{NSPoint, NSRect, NSSize};

        let panel_class = Self::floating_surface_panel_class();
        let window: objc2::rc::Retained<NSPanel> = unsafe {
            let this: objc2::rc::Allocated<NSPanel> = objc2::msg_send![panel_class, alloc];
            objc2::msg_send![
                this,
                initWithContentRect: NSRect::new(
                    NSPoint::new(0.0, 0.0),
                    NSSize::new(width, height),
                ),
                styleMask: NSWindowStyleMask::Borderless
                    | NSWindowStyleMask::NonactivatingPanel,
                backing: NSBackingStoreType::Buffered,
                defer: false,
            ]
        };
        window.setFloatingPanel(false);
        window.setBecomesKeyOnlyIfNeeded(false);
        window.setMovableByWindowBackground(false);
        window.setHidesOnDeactivate(true);
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(true);
        unsafe { window.setReleasedWhenClosed(false) };
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::FullScreenAuxiliary | NSWindowCollectionBehavior::Transient,
        );
        if let Some(content) = window.contentView() {
            content.setWantsLayer(true);
        }
        unsafe { parent_window.addChildWindow_ordered(&window, NSWindowOrderingMode::Above) };
        window
    }

    #[cfg(target_os = "macos")]
    fn attach_cef_view_to_child_window(
        child: &objc2_app_kit::NSPanel,
        cef_view: &objc2_app_kit::NSView,
    ) {
        use objc2_app_kit::NSAutoresizingMaskOptions;

        let Some(content) = child.contentView() else {
            return;
        };
        if !cef_view.isDescendantOf(&content) {
            cef_view.removeFromSuperview();
            content.addSubview(cef_view);
        }
        // Track the content view's real bounds rather than the requested size: a titled
        // window's content is shorter than its frame, so computing this by hand leaves the web
        // view smaller than the window and the background showing around it. Autoresizing keeps
        // it correct through later resizes.
        let bounds = content.bounds();
        cef_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        let f = cef_view.frame();
        if (f.origin.x - bounds.origin.x).abs() > 0.5
            || (f.origin.y - bounds.origin.y).abs() > 0.5
            || (f.size.width - bounds.size.width).abs() > 0.5
            || (f.size.height - bounds.size.height).abs() > 0.5
        {
            cef_view.setFrame(bounds);
        }
    }

    /// Make the child panel the key window if it is not already.
    ///
    /// First responder inside the panel is not enough: AppKit delivers keys to the *key window*,
    /// so anything that takes key back — activation, a pane hover grab — silently steals typing.
    /// The check makes this cheap enough to call every frame.
    #[cfg(target_os = "macos")]
    pub fn ensure_child_window_key(&self, webview: &Entity) -> bool {
        let Some(browser) = self.browsers.get(webview) else {
            return false;
        };
        let child = browser.child_window.borrow().clone();
        let Some(child) = child else {
            return false;
        };
        // Only while our own app is active. AppKit correctly resigns key when the user switches
        // apps, and re-taking it every frame captures their typing system-wide.
        let active = objc2_foundation::MainThreadMarker::new()
            .is_some_and(|mtm| objc2_app_kit::NSApplication::sharedApplication(mtm).isActive());
        if !active || !child.isVisible() || child.isKeyWindow() {
            return false;
        }
        child.makeKeyWindow();
        true
    }

    #[cfg(not(target_os = "macos"))]
    pub fn ensure_child_window_key(&self, _: &Entity) -> bool {
        false
    }

    /// Order the child window out, returning key status to the parent.
    ///
    /// The window and the view inside it are kept, so reopening is a reposition rather than a
    /// rebuild — a browser teardown per open is what the old reveal handshake existed to paper over.
    #[cfg(target_os = "macos")]
    pub fn hide_child_window(&self, webview: &Entity) -> bool {
        let Some(browser) = self.browsers.get(webview) else {
            return false;
        };
        let child = browser.child_window.borrow().clone();
        let Some(child) = child else {
            return false;
        };
        if !child.isVisible() {
            return false;
        }
        if let Some(parent) = child.parentWindow() {
            parent.makeKeyWindow();
        }
        child.orderOut(None);
        true
    }

    #[cfg(not(target_os = "macos"))]
    pub fn hide_child_window(&self, _: &Entity) -> bool {
        false
    }

    #[cfg(not(target_os = "macos"))]
    pub fn host_in_child_window(&self, _: &Entity, _: f64, _: f64, _: f64, _: f64) -> bool {
        false
    }

    #[cfg(target_os = "macos")]
    pub fn raise_windowed_to_front(&self, webview: &Entity) {
        use objc2::ClassType;
        use objc2_app_kit::{NSView, NSWindowOrderingMode};
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        if !browser.windowed {
            return;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let target = browser
            .native_liquid_glass
            .as_ref()
            .map(|glass| glass.as_super())
            .unwrap_or(view);
        let Some(parent) = (unsafe { target.superview() }) else {
            return;
        };
        if view_is_frontmost_subview(&parent, target) {
            return;
        }
        parent.addSubview_positioned_relativeTo(target, NSWindowOrderingMode::Above, None);
    }

    #[cfg(not(target_os = "macos"))]
    pub fn raise_windowed_to_front(&self, _: &Entity) {}

    /// Set the `zPosition` of a windowed browser's native view (the liquid-glass container when
    /// present). The layout composites as a sibling `CALayer` at `zPosition` 100, and a plain
    /// windowed view sits at 0 — so `raise_windowed_to_front` (subview order) cannot lift the
    /// command-bar modal above the sidebar/header overlay. A higher `zPosition` can.
    #[cfg(target_os = "macos")]
    pub fn set_windowed_z_position(&self, webview: &Entity, z: f64) {
        use objc2::ClassType;
        use objc2_app_kit::NSView;
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        if !browser.windowed {
            return;
        }
        if browser.last_z_position.get() == Some(z) {
            return;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let target = browser
            .native_liquid_glass
            .as_ref()
            .map(|glass| glass.as_super())
            .unwrap_or(view);
        target.setWantsLayer(true);
        if let Some(layer) = target.layer() {
            layer.setZPosition(z);
            browser.last_z_position.set(Some(z));
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn set_windowed_z_position(&self, _: &Entity, _: f64) {}

    #[cfg(target_os = "macos")]
    pub fn lower_windowed_to_back(&self, webview: &Entity) {
        use objc2::ClassType;
        use objc2_app_kit::{NSView, NSWindowOrderingMode};
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        if !browser.windowed {
            return;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        if let Some(glass) = &browser.native_liquid_glass {
            let glass_view = glass.as_super();
            let Some(parent) = (unsafe { glass_view.superview() }) else {
                return;
            };
            parent.addSubview_positioned_relativeTo(glass_view, NSWindowOrderingMode::Below, None);
        } else {
            let Some(parent) = (unsafe { view.superview() }) else {
                return;
            };
            parent.addSubview_positioned_relativeTo(view, NSWindowOrderingMode::Below, None);
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub fn lower_windowed_to_back(&self, _: &Entity) {}

    #[cfg(target_os = "macos")]
    pub fn nudge_windowed_repaint(&self, webview: &Entity) -> bool {
        use objc2_app_kit::NSView;
        let Some(browser) = self.browsers.get(webview) else {
            return false;
        };
        if !browser.windowed {
            return false;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return false;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        Self::refresh_windowed_transparency(browser, view);
        browser.host.was_resized();
        browser.last_frame.set(None);
        true
    }

    #[cfg(not(target_os = "macos"))]
    pub fn nudge_windowed_repaint(&self, _: &Entity) -> bool {
        false
    }

    /// Closes the browser associated with the given webview entity.
    ///
    /// The browser will be removed from the hash map after closing.
    pub fn close(&mut self, webview: &Entity) {
        crate::browser_process::permission_handler::revoke_webview_permissions(*webview);
        if let Some(browser) = self.browsers.remove(webview) {
            browser.host.close_dev_tools();
            #[cfg(target_os = "macos")]
            objc2::rc::autoreleasepool(|_| {
                use objc2::ClassType;
                use objc2_app_kit::NSView;
                #[cfg(feature = "native-video-overlay")]
                if let Some(overlay) = browser.media_overlay.borrow_mut().take() {
                    let view: &NSView = &overlay.view;
                    view.removeFromSuperview();
                    unsafe { overlay.player.pause() };
                }
                if let Some(child) = browser.child_window.borrow_mut().take() {
                    if let Some(parent) = child.parentWindow() {
                        parent.removeChildWindow(&child);
                    }
                    child.orderOut(None);
                    child.close();
                }
                if let Some(shield) = browser.interaction_shield.borrow_mut().take() {
                    shield.removeFromSuperview();
                }
                if let Some(glass) = &browser.native_liquid_glass {
                    glass.setContentView(None);
                    glass.as_super().removeFromSuperview();
                }
                if browser.windowed {
                    let handle = browser.host.window_handle();
                    if !handle.is_null() {
                        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
                        view.removeFromSuperview();
                    }
                }
            });
            browser.host.close_browser(true as _);
            debug!("Closed browser with webview: {:?}", webview);
        }
    }

    /// Force-closes every browser still tracked in [`Self::browsers`], returning the closed
    /// webview entities.
    pub fn close_all(&mut self) -> Vec<Entity> {
        let entities: Vec<Entity> = self.browsers.keys().copied().collect();
        for entity in &entities {
            self.close(entity);
        }
        entities
    }

    /// Drops the shared CEF request context before `cef::shutdown()`.
    pub fn release_shared_context(&mut self) {
        self.shared_disk_context = None;
    }

    /// Shows the DevTools for the specified webview.
    pub fn show_devtool(&self, webview: &Entity) {
        let Some(browser) = self.browsers.get(webview) else {
            return;
        };
        browser.host.show_dev_tools(
            Some(&WindowInfo::default()),
            Some(
                &mut ClientHandlerBuilder::new(DevToolRenderHandlerBuilder::build())
                    .with_life_span_handler(LifeSpanHandlerBuilder::build(
                        *webview,
                        browser.webview_popup_sender.clone(),
                        browser.texture_wake.clone(),
                    ))
                    .build(),
            ),
            Some(&BrowserSettings::default()),
            None,
        );
    }

    /// Closes the DevTools for the specified webview.
    pub fn close_devtools(&self, webview: &Entity) {
        if let Some(browser) = self.browsers.get(webview) {
            browser.host.close_dev_tools();
        }
    }

    /// Navigate backwards.
    ///
    /// ## Reference
    ///
    /// - [`GoBack`](https://cef-builds.spotifycdn.com/docs/122.0/classCefBrowser.html#a85b02760885c070e4ad2a2705cea56cb)
    pub fn go_back(&self, webview: &Entity) -> Option<(u64, u64)> {
        let browser = self.browsers.get(webview)?;
        let can = browser.client.can_go_back();
        if can != 1 {
            return None;
        }
        let revision = browser.bin_ipc_context.history();
        browser.client.go_back();
        Some((browser.bin_ipc_context.surface_generation(), revision))
    }

    /// Navigate forwards.
    ///
    /// ## Reference
    ///
    /// - [`GoForward`](https://cef-builds.spotifycdn.com/docs/122.0/classCefBrowser.html#aa8e97fc210ee0e73f16b2d98482419d0)
    pub fn go_forward(&self, webview: &Entity) -> Option<(u64, u64)> {
        let browser = self.browsers.get(webview)?;
        let can = browser.client.can_go_forward();
        if can != 1 {
            return None;
        }
        let revision = browser.bin_ipc_context.history();
        browser.client.go_forward();
        Some((browser.bin_ipc_context.surface_generation(), revision))
    }

    /// Navigate a specific webview to a new URL.
    pub fn execute_js(&self, webview: &Entity, script: &str) {
        if let Some(browser) = self.browsers.get(webview)
            && let Some(frame) = browser.client.main_frame()
        {
            frame.execute_java_script(Some(&script.into()), None, 0);
        }
    }

    pub fn evaluate_js_with_result(&self, webview: &Entity, expression: &str) -> Option<i32> {
        let browser = self.browsers.get(webview)?;
        if browser.devtools_observer.borrow().is_none() {
            let mut observer = EvalDevToolsObserver::build(
                *webview,
                browser.eval_tx.clone(),
                browser.texture_wake.clone(),
            );
            let reg = browser
                .host
                .add_dev_tools_message_observer(Some(&mut observer));
            *browser.devtools_observer.borrow_mut() = reg;
        }
        let mut params = dictionary_value_create()?;
        params.set_string(Some(&"expression".into()), Some(&expression.into()));
        params.set_bool(Some(&"returnByValue".into()), 1);
        params.set_bool(Some(&"awaitPromise".into()), 1);
        let message_id = browser.host.execute_dev_tools_method(
            0,
            Some(&"Runtime.evaluate".into()),
            Some(&mut params),
        );
        (message_id > 0).then_some(message_id)
    }

    pub fn navigate(&self, webview: &Entity, url: &str) -> Option<(u64, u64)> {
        let browser = self.browsers.get(webview)?;
        let frame = browser.client.main_frame()?;
        let revision = browser.bin_ipc_context.navigate(url);
        frame.load_url(Some(&url.into()));
        Some((browser.bin_ipc_context.surface_generation(), revision))
    }

    /// Reload a specific webview (normal reload, may use cache — browser ⌘R / Ctrl+R).
    pub fn reload_webview(&self, webview: &Entity) -> Option<(u64, u64)> {
        let browser = self.browsers.get(webview)?;
        let revision = browser.bin_ipc_context.reload();
        browser.client.reload();
        Some((browser.bin_ipc_context.surface_generation(), revision))
    }

    pub fn stop_loading_webview(&self, webview: &Entity) {
        if let Some(browser) = self.browsers.get(webview) {
            browser.client.stop_load();
        }
    }

    /// Hard-reload a specific webview (bypass HTTP cache — browser ⌘⇧R / Ctrl+Shift+R).
    pub fn reload_webview_ignore_cache(&self, webview: &Entity) -> Option<(u64, u64)> {
        let browser = self.browsers.get(webview)?;
        let revision = browser.bin_ipc_context.reload();
        browser.client.reload_ignore_cache();
        Some((browser.bin_ipc_context.surface_generation(), revision))
    }

    /// Returns the current zoom level for the specified webview.
    ///
    /// ## Reference
    ///
    /// - [`GetZoomLevel`](https://cef-builds.spotifycdn.com/docs/122.0/classCefBrowserHost.html#a524d4a358287dab284c0dfec6d6d229e)
    pub fn zoom_level(&self, webview: &Entity) -> Option<f64> {
        self.browsers
            .get(webview)
            .map(|browser| browser.host.zoom_level())
    }

    /// Sets the zoom level for the specified webview.
    ///
    /// ## Reference
    ///
    /// - [`SetZoomLevel`](https://cef-builds.spotifycdn.com/docs/122.0/classCefBrowserHost.html#af2b7bf250ac78345117cd575190f2f7b)
    pub fn set_zoom_level(&self, webview: &Entity, zoom_level: f64) {
        if let Some(browser) = self.browsers.get(webview) {
            browser.host.set_zoom_level(zoom_level);
        }
    }

    /// Sets whether the audio is muted for the specified webview.
    ///
    /// ## Reference
    ///
    /// - [`SetAudioMuted`](https://cef-builds.spotifycdn.com/docs/122.0/classCefBrowserHost.html#a153d179c9ff202c8bb8869d2e9a820a2)
    pub fn set_audio_muted(&self, webview: &Entity, muted: bool) {
        if let Some(browser) = self.browsers.get(webview) {
            browser.host.set_audio_muted(muted as _);
        }
    }

    #[inline]
    pub fn reload(&self) {
        for browser in self.browsers.values() {
            info!("Reloading browser");
            browser.client.reload();
        }
    }

    /// ## Reference
    ///
    /// - [`ImeSetComposition`](https://cef-builds.spotifycdn.com/docs/122.0/classCefBrowserHost.html#a567b41fb2d3917843ece3b57adc21ebe)
    pub fn set_ime_composition(&self, text: &str, cursor_utf16: Option<u32>) {
        for browser in self
            .browsers
            .values()
            .filter(|b| b.client.focused_frame().is_some())
        {
            Self::set_ime_composition_on(browser, text, cursor_utf16);
        }
    }

    pub fn set_ime_composition_for(&self, webview: &Entity, text: &str, cursor_utf16: Option<u32>) {
        if let Some(browser) = self.browsers.get(webview) {
            if !browser.windowed {
                browser.host.set_focus(true as _);
            }
            Self::set_ime_composition_on(browser, text, cursor_utf16);
        }
    }

    fn set_ime_composition_on(browser: &WebviewBrowser, text: &str, cursor_utf16: Option<u32>) {
        let underlines = make_underlines_for(text, cursor_utf16.map(|i| (i, i)));
        let i = text.encode_utf16().count();
        let selection_range = Range {
            from: i as _,
            to: i as _,
        };
        let replacement_range = Self::ime_caret_range_for();
        browser.host.ime_set_composition(
            Some(&text.into()),
            Some(&underlines),
            Some(&replacement_range),
            Some(&selection_range),
        );
    }

    /// ## Reference
    ///
    /// [`ImeCancelComposition`](https://cef-builds.spotifycdn.com/docs/122.0/classCefBrowserHost.html#ac12a8076859d0c1e58e55080f698e7a9)
    pub fn ime_cancel_composition(&self) {
        for browser in self
            .browsers
            .values()
            .filter(|b| b.client.focused_frame().is_some())
        {
            browser.host.ime_cancel_composition();
        }
    }

    pub fn ime_cancel_composition_for(&self, webview: &Entity) {
        if let Some(browser) = self.browsers.get(webview) {
            if !browser.windowed {
                browser.host.set_focus(true as _);
            }
            browser.host.ime_cancel_composition();
        }
    }

    /// ## Reference
    ///
    /// [`ImeSetComposition`](https://cef-builds.spotifycdn.com/docs/122.0/classCefBrowserHost.html#a567b41fb2d3917843ece3b57adc21ebe)
    pub fn ime_finish_composition(&self, keep_selection: bool) {
        for browser in self
            .browsers
            .values()
            .filter(|b| b.client.focused_frame().is_some())
        {
            browser.host.ime_finish_composing_text(keep_selection as _);
        }
    }

    pub fn ime_finish_composition_for(&self, webview: &Entity, keep_selection: bool) {
        if let Some(browser) = self.browsers.get(webview) {
            if !browser.windowed {
                browser.host.set_focus(true as _);
            }
            browser.host.ime_finish_composing_text(keep_selection as _);
        }
    }

    pub fn set_ime_commit_text(&self, text: &str) {
        for browser in self
            .browsers
            .values()
            .filter(|b| b.client.focused_frame().is_some())
        {
            Self::set_ime_commit_text_on(browser, text);
        }
    }

    pub fn set_ime_commit_text_for(&self, webview: &Entity, text: &str) {
        if let Some(browser) = self.browsers.get(webview) {
            if !browser.windowed {
                browser.host.set_focus(true as _);
            }
            Self::set_ime_commit_text_on(browser, text);
        }
    }

    fn set_ime_commit_text_on(browser: &WebviewBrowser, text: &str) {
        let replacement_range = Self::ime_caret_range_for();
        browser
            .host
            .ime_commit_text(Some(&text.into()), Some(&replacement_range), 0);
    }

    fn persistent_request_context_settings(
        cache_path: &str,
        accept_language_list: &str,
    ) -> RequestContextSettings {
        let mut settings = RequestContextSettings::default();
        settings.cache_path = cache_path.into();
        settings.persist_session_cookies = 1;
        settings.accept_language_list = accept_language_list.into();
        settings
    }

    fn ensure_shared_disk_context(
        &mut self,
        requester: Requester,
        root: &str,
        accept_language_list: &str,
        wake: Option<TextureWake>,
    ) {
        if self.shared_disk_context.is_some() {
            return;
        }
        let mut context = cef::request_context_create_context(
            Some(&Self::persistent_request_context_settings(
                root,
                accept_language_list,
            )),
            Some(&mut RequestContextHandlerBuilder::build()),
        );
        if let Some(context) = context.as_mut() {
            let cfg = resolved_cef_embedded_page_config();
            context.register_scheme_handler_factory(
                Some(&cfg.scheme.as_str().into()),
                None,
                Some(&mut LocalSchemaHandlerBuilder::build(
                    requester.clone(),
                    wake.clone(),
                )),
            );
            for route in &cfg.scheme_routes {
                if !route.register_handler {
                    continue;
                }
                context.register_scheme_handler_factory(
                    Some(&route.scheme.as_str().into()),
                    None,
                    Some(&mut LocalSchemaHandlerBuilder::build(
                        requester.clone(),
                        wake.clone(),
                    )),
                );
            }
        }
        self.shared_disk_context = context;
    }

    fn ephemeral_request_context(
        requester: Requester,
        accept_language_list: &str,
        wake: Option<TextureWake>,
    ) -> Option<RequestContext> {
        let settings = RequestContextSettings {
            accept_language_list: accept_language_list.into(),
            ..Default::default()
        };
        let mut context = cef::request_context_create_context(
            Some(&settings),
            Some(&mut RequestContextHandlerBuilder::build()),
        );
        if let Some(context) = context.as_mut() {
            let cfg = resolved_cef_embedded_page_config();
            context.register_scheme_handler_factory(
                Some(&cfg.scheme.as_str().into()),
                None,
                Some(&mut LocalSchemaHandlerBuilder::build(
                    requester.clone(),
                    wake.clone(),
                )),
            );
            for route in &cfg.scheme_routes {
                if !route.register_handler {
                    continue;
                }
                context.register_scheme_handler_factory(
                    Some(&route.scheme.as_str().into()),
                    None,
                    Some(&mut LocalSchemaHandlerBuilder::build(
                        requester.clone(),
                        wake.clone(),
                    )),
                );
            }
        }
        context
    }

    pub fn set_accept_language_list(&mut self, accept_language_list: &str) {
        if accept_language_list.trim().is_empty() {
            return;
        }
        if let Some(context) = self.shared_disk_context.as_ref() {
            Self::set_accept_language_preference(context, accept_language_list);
        }
        for browser in self.browsers.values() {
            if let Some(context) = browser.host.request_context() {
                Self::set_accept_language_preference(&context, accept_language_list);
            }
        }
    }

    fn set_accept_language_preference(context: &RequestContext, accept_language_list: &str) {
        let name: CefString = "intl.accept_languages".into();
        if context.can_set_preference(Some(&name)) == 0 {
            return;
        }
        let Some(mut value) = value_create() else {
            return;
        };
        if value.set_string(Some(&accept_language_list.into())) == 0 {
            return;
        }
        let mut error = CefString::default();
        if context.set_preference(Some(&name), Some(&mut value), Some(&mut error)) == 0 {
            warn!("failed to set CEF accept-language preference");
        }
    }

    pub fn set_color_scheme(&mut self, mode: CefColorMode) {
        self.color_scheme = mode;
        for wb in self.browsers.values() {
            Self::apply_emulated_color_scheme(&wb.host, mode);
        }
    }

    fn apply_emulated_color_scheme(host: &BrowserHost, mode: CefColorMode) {
        let Some(mut params) = dictionary_value_create() else {
            return;
        };
        let Some(mut features) = list_value_create() else {
            return;
        };
        let value = match mode {
            CefColorMode::Light => Some("light"),
            CefColorMode::Dark => Some("dark"),
            CefColorMode::System => None,
        };
        if let Some(value) = value
            && let Some(mut feature) = dictionary_value_create()
        {
            feature.set_string(Some(&"name".into()), Some(&"prefers-color-scheme".into()));
            feature.set_string(Some(&"value".into()), Some(&value.into()));
            features.set_dictionary(0, Some(&mut feature));
        }
        params.set_list(Some(&"features".into()), Some(&mut features));
        host.execute_dev_tools_method(
            0,
            Some(&"Emulation.setEmulatedMedia".into()),
            Some(&mut params),
        );
    }

    fn client_handler(
        &self,
        webview: Entity,
        size: SharedViewSize,
        device_scale: SharedDeviceScaleFactor,
        ipc_event_sender: Sender<IpcEventRaw>,
        bin_ipc_event_sender: Sender<BinIpcEventRaw>,
        history_swipe_sender: Sender<HistorySwipeRaw>,
        snapshot_result_sender: Sender<SnapshotResultRaw>,
        system_cursor_icon_sender: SystemCursorIconSenderInner,
        webview_loading_state_sender: WebviewLoadingStateSenderInner,
        webview_committed_nav_sender: WebviewCommittedNavigationSenderInner,
        webview_cef_state_sender: WebviewCefStateSenderInner,
        console_sender: CefConsoleSenderInner,
        network_sender: CefNetworkSenderInner,
        media_permission_sender: MediaPermissionSenderInner,
        webview_popup_sender: WebviewPopupSenderInner,
        renderer_terminated_sender: WebviewRendererTerminatedSenderInner,
        texture_wake: Option<TextureWake>,
        cancel_native_focus: bool,
        bin_ipc_context: BinIpcContext,
    ) -> Client {
        let control_wake = self.effective_control_wake(texture_wake.clone());
        let client = ClientHandlerBuilder::new(RenderHandlerBuilder::build(
            webview,
            texture_wake,
            size.clone(),
            device_scale.clone(),
        ))
        .with_wake(control_wake.clone());
        let client = if cancel_native_focus {
            client.with_focus_handler(FocusCanceler::build(control_wake.clone()))
        } else {
            client
        };
        client
            .with_display_handler(DisplayHandlerBuilder::build(
                webview,
                system_cursor_icon_sender,
                webview_cef_state_sender,
                console_sender,
                control_wake.clone(),
            ))
            .with_load_handler(WebviewLoadHandlerBuilder::build(
                webview,
                webview_loading_state_sender,
                webview_committed_nav_sender,
                bin_ipc_context.clone(),
                control_wake.clone(),
            ))
            .with_life_span_handler(LifeSpanHandlerBuilder::build(
                webview,
                webview_popup_sender.clone(),
                control_wake.clone(),
            ))
            .with_request_handler(RequestHandlerBuilder::build(
                webview,
                webview_popup_sender,
                renderer_terminated_sender,
                network_sender,
                control_wake.clone(),
            ))
            .with_permission_handler(PermissionHandlerBuilder::build(
                webview,
                media_permission_sender,
                control_wake,
            ))
            .with_message_handler(JsEmitEventHandler::new(webview, ipc_event_sender))
            .with_message_handler(HistorySwipeHandler::new(webview, history_swipe_sender))
            .with_message_handler(BinEmitEventHandler::new(
                webview,
                bin_ipc_event_sender,
                bin_ipc_context.clone(),
            ))
            .with_message_handler(BinDocumentContextHandler::new(bin_ipc_context))
            .with_message_handler(SnapshotResultHandler::new(webview, snapshot_result_sender))
            .build()
    }

    #[inline]
    fn ime_caret_range_for() -> Range {
        // Use sentinel replacement range to indicate caret position
        Range {
            from: u32::MAX,
            to: u32::MAX,
        }
    }

    fn create_extra_info(
        scripts: &[String],
        uri: &str,
        surface_generation: u64,
        ipc_epoch: u64,
    ) -> Option<DictionaryValue> {
        let extra = dictionary_value_create()?;
        if !scripts.is_empty() {
            extra.set_string(
                Some(&CefString::from(INIT_SCRIPT_KEY)),
                Some(&CefString::from(scripts.join(";").as_str())),
            );
            extra.set_string(
                Some(&CefString::from(INIT_SCRIPT_URL_KEY)),
                Some(&CefString::from(uri)),
            );
        }
        extra.set_string(
            Some(&CefString::from(BIN_IPC_SURFACE_GENERATION_KEY)),
            Some(&CefString::from(surface_generation.to_string().as_str())),
        );
        extra.set_string(
            Some(&CefString::from(BIN_IPC_EPOCH_KEY)),
            Some(&CefString::from(ipc_epoch.to_string().as_str())),
        );
        Some(extra)
    }
}

#[allow(clippy::unnecessary_cast)]
pub fn modifiers_from_mouse_buttons<'a>(buttons: impl IntoIterator<Item = &'a MouseButton>) -> u32 {
    let mut modifiers = cef_event_flags_t::EVENTFLAG_NONE.0 as u32;
    for button in buttons {
        match button {
            MouseButton::Left => {
                modifiers |= cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0 as u32
            }
            MouseButton::Right => {
                modifiers |= cef_event_flags_t::EVENTFLAG_RIGHT_MOUSE_BUTTON.0 as u32
            }
            MouseButton::Middle => {
                modifiers |= cef_event_flags_t::EVENTFLAG_MIDDLE_MOUSE_BUTTON.0 as u32
            }
            _ => {}
        }
    }
    modifiers
}

#[allow(clippy::unnecessary_cast)]
pub fn modifiers_from_native_mouse_buttons(buttons: NativeMouseButtons) -> u32 {
    let mut modifiers = cef_event_flags_t::EVENTFLAG_NONE.0 as u32;
    if buttons.left {
        modifiers |= cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0 as u32;
    }
    if buttons.right {
        modifiers |= cef_event_flags_t::EVENTFLAG_RIGHT_MOUSE_BUTTON.0 as u32;
    }
    if buttons.middle {
        modifiers |= cef_event_flags_t::EVENTFLAG_MIDDLE_MOUSE_BUTTON.0 as u32;
    }
    modifiers
}

pub fn make_underlines_for(
    text: &str,
    selection_utf16: Option<(u32, u32)>,
) -> Vec<CompositionUnderline> {
    let len16 = utf16_len(text);

    let base = CompositionUnderline {
        size: size_of::<CompositionUnderline>(),
        range: Range { from: 0, to: len16 },
        color: 0,
        background_color: 0,
        thick: 0,
        style: Default::default(),
    };

    if let Some((from, to)) = selection_utf16
        && from < to
    {
        let sel = CompositionUnderline {
            size: size_of::<CompositionUnderline>(),
            range: Range { from, to },
            color: 0,
            background_color: 0,
            thick: 1,
            style: Default::default(),
        };
        return vec![base, sel];
    }
    vec![base]
}

#[inline]
fn utf16_len(s: &str) -> u32 {
    s.encode_utf16().count() as u32
}

#[allow(dead_code)]
fn utf16_index_from_byte(s: &str, byte_idx: usize) -> u32 {
    s[..byte_idx].encode_utf16().count() as u32
}

pub fn windowless_frame_rate_from_refresh_millihertz(refresh_rate_millihertz: Option<u32>) -> i32 {
    refresh_rate_millihertz
        .map(|millihertz| ((millihertz.saturating_add(999)) / 1000).max(1) as i32)
        .unwrap_or(DEFAULT_WINDOWLESS_FRAME_RATE)
}

pub fn windowless_frame_interval_from_refresh_millihertz(
    refresh_rate_millihertz: Option<u32>,
) -> Duration {
    windowless_frame_interval_from_frame_rate(windowless_frame_rate_from_refresh_millihertz(
        refresh_rate_millihertz,
    ))
}

pub fn windowless_frame_interval_from_frame_rate(frame_rate: i32) -> Duration {
    Duration::from_nanos(
        (1_000_000_000 / normalize_windowless_frame_rate(frame_rate) as u64).max(1),
    )
}

fn normalize_windowless_frame_rate(frame_rate: i32) -> i32 {
    frame_rate.max(1)
}

/// `subviews` is ordered back-to-front, so the frontmost sibling is the last element.
#[cfg(target_os = "macos")]
fn view_is_frontmost_subview(parent: &objc2_app_kit::NSView, view: &objc2_app_kit::NSView) -> bool {
    let subviews = parent.subviews();
    let count = subviews.count();
    count > 0 && core::ptr::eq(&*subviews.objectAtIndex(count - 1), view)
}

impl Browsers {
    #[cfg(target_os = "macos")]
    pub fn windowed_view_matches_window(&self, webview: &Entity, expected: isize) -> bool {
        use objc2_app_kit::{NSView, NSWindow};
        if expected == 0 {
            return false;
        }
        let Some(browser) = self.browsers.get(webview) else {
            return false;
        };
        if !browser.windowed {
            return false;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return false;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let Some(mut window) = view.window() else {
            return false;
        };
        for _ in 0..8 {
            if (&*window as *const NSWindow) as isize == expected {
                return true;
            }
            let Some(parent) = window.parentWindow() else {
                return false;
            };
            window = parent;
        }
        false
    }

    #[cfg(not(target_os = "macos"))]
    pub fn windowed_view_matches_window(&self, _: &Entity, _: isize) -> bool {
        false
    }

    #[cfg(target_os = "macos")]
    pub fn try_raise_windowed_to_front(&self, webview: &Entity) -> bool {
        use objc2::ClassType;
        use objc2_app_kit::{NSView, NSWindowOrderingMode};
        let Some(browser) = self.browsers.get(webview) else {
            return false;
        };
        if !browser.windowed {
            return false;
        }
        let handle = browser.host.window_handle();
        if handle.is_null() {
            return false;
        }
        let view: &NSView = unsafe { &*handle.cast::<NSView>() };
        let target = browser
            .native_liquid_glass
            .as_ref()
            .map(|glass| glass.as_super())
            .unwrap_or(view);
        if target.window().is_none() {
            return false;
        }
        let Some(parent) = (unsafe { target.superview() }) else {
            return false;
        };
        let subviews = parent.subviews();
        let count = subviews.count();
        if count > 0 && core::ptr::eq(&*subviews.objectAtIndex(count - 1), target) {
            return true;
        }
        parent.addSubview_positioned_relativeTo(target, NSWindowOrderingMode::Above, None);
        let subviews = parent.subviews();
        let count = subviews.count();
        count > 0 && core::ptr::eq(&*subviews.objectAtIndex(count - 1), target)
    }

    #[cfg(not(target_os = "macos"))]
    pub fn try_raise_windowed_to_front(&self, _: &Entity) -> bool {
        false
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use cef::rc::ConvertReturnValue;
    use cef_dll_sys::{_cef_browser_host_t, _cef_browser_t, cef_base_ref_counted_t};
    use std::os::raw::c_int;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Default)]
    pub(crate) struct FakeCloseLog {
        pub(crate) devtools_closed: usize,
        pub(crate) force_closes: Vec<(Entity, bool)>,
    }

    #[repr(C)]
    struct FakeBrowser {
        raw: _cef_browser_t,
        refs: AtomicUsize,
    }

    #[repr(C)]
    struct FakeBrowserHost {
        raw: _cef_browser_host_t,
        refs: AtomicUsize,
        entity: Entity,
        log: Arc<Mutex<FakeCloseLog>>,
    }

    unsafe extern "C" fn browser_add_ref(base: *mut cef_base_ref_counted_t) {
        let this = unsafe { &*(base as *mut FakeBrowser) };
        this.refs.fetch_add(1, Ordering::Relaxed);
    }

    unsafe extern "C" fn browser_release(base: *mut cef_base_ref_counted_t) -> c_int {
        let ptr = base as *mut FakeBrowser;
        let prev = unsafe { &*ptr }.refs.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            unsafe { drop(Box::from_raw(ptr)) };
            1
        } else {
            0
        }
    }

    unsafe extern "C" fn host_add_ref(base: *mut cef_base_ref_counted_t) {
        let this = unsafe { &*(base as *mut FakeBrowserHost) };
        this.refs.fetch_add(1, Ordering::Relaxed);
    }

    unsafe extern "C" fn host_release(base: *mut cef_base_ref_counted_t) -> c_int {
        let ptr = base as *mut FakeBrowserHost;
        let prev = unsafe { &*ptr }.refs.fetch_sub(1, Ordering::AcqRel);
        if prev == 1 {
            unsafe { drop(Box::from_raw(ptr)) };
            1
        } else {
            0
        }
    }

    unsafe extern "C" fn host_close_browser(self_: *mut _cef_browser_host_t, force_close: c_int) {
        let this = unsafe { &*(self_ as *mut FakeBrowserHost) };
        this.log
            .lock()
            .unwrap()
            .force_closes
            .push((this.entity, force_close != 0));
    }

    unsafe extern "C" fn host_close_dev_tools(self_: *mut _cef_browser_host_t) {
        let this = unsafe { &*(self_ as *mut FakeBrowserHost) };
        this.log.lock().unwrap().devtools_closed += 1;
    }

    impl Browsers {
        pub(crate) fn insert_fake_browser_for_test(
            &mut self,
            webview: Entity,
            log: Arc<Mutex<FakeCloseLog>>,
        ) {
            let mut raw_browser: _cef_browser_t = unsafe { std::mem::zeroed() };
            raw_browser.base.size = size_of::<_cef_browser_t>();
            raw_browser.base.add_ref = Some(browser_add_ref);
            raw_browser.base.release = Some(browser_release);
            let browser_ptr = Box::into_raw(Box::new(FakeBrowser {
                raw: raw_browser,
                refs: AtomicUsize::new(1),
            }));
            let client: Browser = (browser_ptr as *mut _cef_browser_t).wrap_result();

            let mut raw_host: _cef_browser_host_t = unsafe { std::mem::zeroed() };
            raw_host.base.size = size_of::<_cef_browser_host_t>();
            raw_host.base.add_ref = Some(host_add_ref);
            raw_host.base.release = Some(host_release);
            raw_host.close_browser = Some(host_close_browser);
            raw_host.close_dev_tools = Some(host_close_dev_tools);
            let host_ptr = Box::into_raw(Box::new(FakeBrowserHost {
                raw: raw_host,
                refs: AtomicUsize::new(1),
                entity: webview,
                log,
            }));
            let host: BrowserHost = (host_ptr as *mut _cef_browser_host_t).wrap_result();

            let (popup_tx, _) = async_channel::unbounded();
            let (eval_tx, _) = async_channel::unbounded();
            let entry = WebviewBrowser {
                client,
                host,
                size: Rc::new(Cell::new(Vec2::ONE)),
                device_scale: Rc::new(Cell::new(1.0)),
                windowless_frame_rate: Cell::new(DEFAULT_WINDOWLESS_FRAME_RATE),
                hidden: Cell::new(false),
                last_mouse_move: Cell::new(None),
                last_frame: Cell::new(None),
                last_corner_radius: Cell::new(None),
                last_corner_radius_all_corners: Cell::new(None),
                last_focus_ring: Cell::new(None),
                last_z_position: Cell::new(None),
                last_renderer_focus: Cell::new(None),
                windowed: false,
                bin_ipc_context: BinIpcContext::new(1, "https://example.com/", false),
                allow_native_focus: false,
                webview_popup_sender: popup_tx,
                eval_tx,
                devtools_observer: RefCell::new(None),
                texture_wake: None,
                #[cfg(target_os = "macos")]
                native_liquid_glass: None,
                #[cfg(target_os = "macos")]
                child_window: RefCell::new(None),
                #[cfg(target_os = "macos")]
                interaction_shield: RefCell::new(None),
                #[cfg(all(target_os = "macos", feature = "native-video-overlay"))]
                media_overlay: RefCell::new(None),
                #[cfg(target_os = "macos")]
                corner_cover: RefCell::new(None),
                last_corner_cover: Cell::new(None),
                #[cfg(target_os = "macos")]
                agent_badge: RefCell::new(None),
                #[cfg(target_os = "macos")]
                agent_badge_img: RefCell::new(None),
                last_badge: Cell::new(None),
            };
            self.browsers.insert(webview, entry);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::FakeCloseLog;
    use super::{
        BACKGROUND_WINDOWLESS_FRAME_RATE, Browsers, DEFAULT_WINDOWLESS_FRAME_RATE,
        HIDDEN_WINDOWLESS_FRAME_RATE, MAX_CEF_WHEEL_DELTA, cef_mouse_wheel_event,
        windowless_frame_interval_from_refresh_millihertz,
        windowless_frame_rate_from_refresh_millihertz,
    };
    use crate::core::prelude::{
        NativeMouseButtons, modifiers_from_mouse_buttons, modifiers_from_native_mouse_buttons,
    };
    use bevy::prelude::*;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[test]
    fn close_all_force_closes_every_tracked_browser_and_devtools() {
        let mut world = World::new();
        let first = world.spawn_empty().id();
        let second = world.spawn_empty().id();
        let log = Arc::new(Mutex::new(FakeCloseLog::default()));
        let mut browsers = Browsers::default();
        browsers.insert_fake_browser_for_test(first, Arc::clone(&log));
        browsers.insert_fake_browser_for_test(second, Arc::clone(&log));

        let closed = browsers.close_all();

        assert_eq!(closed.len(), 2);
        assert!(closed.contains(&first));
        assert!(closed.contains(&second));
        assert!(!browsers.has_browser(first));
        assert!(!browsers.has_browser(second));
        let recorded = log.lock().unwrap();
        assert_eq!(recorded.devtools_closed, 2);
        assert_eq!(recorded.force_closes.len(), 2);
        assert!(recorded.force_closes.iter().all(|(_, force)| *force));
        assert!(recorded.force_closes.contains(&(first, true)));
        assert!(recorded.force_closes.contains(&(second, true)));
    }

    #[test]
    fn registered_extension_free_scheme_route_selects_extension_free_context() {
        let default_cfg = crate::util::CefEmbeddedPageConfig::default();
        assert!(!default_cfg.requires_extension_free_context("file:///Users/x/Projects/readme.md"));

        let cfg = default_cfg.with_scheme_routes(vec![crate::util::CefSchemeRoute {
            scheme: "file".to_string(),
            host: "files".to_string(),
            default_document: "files/index.html".to_string(),
            trusted_ipc: true,
            extension_free: true,
            register_handler: true,
            strip_self_host: false,
        }]);
        assert!(cfg.requires_extension_free_context("file:///Users/x/Projects/readme.md"));
        assert!(cfg.requires_extension_free_context("file://"));
        assert!(!cfg.requires_extension_free_context("vmux://layout/"));
        assert!(!cfg.requires_extension_free_context("https://example.com/"));
        assert!(!cfg.requires_extension_free_context("http://example.com/"));
        assert!(!cfg.requires_extension_free_context("about:blank"));
    }

    #[test]
    fn mouse_wheel_rejects_zero_and_non_finite_events() {
        assert!(cef_mouse_wheel_event(Vec2::ZERO, Vec2::ZERO).is_none());
        assert!(cef_mouse_wheel_event(Vec2::NAN, Vec2::Y).is_none());
        assert!(cef_mouse_wheel_event(Vec2::ZERO, Vec2::new(f32::INFINITY, 1.0)).is_none());
    }

    #[test]
    fn mouse_wheel_clamps_large_deltas() {
        let (_, delta_x, delta_y) =
            cef_mouse_wheel_event(Vec2::new(12.0, 34.0), Vec2::new(f32::MAX, -f32::MAX)).unwrap();
        assert_eq!(delta_x, MAX_CEF_WHEEL_DELTA as i32);
        assert_eq!(delta_y, -(MAX_CEF_WHEEL_DELTA as i32));
    }

    #[test]
    fn focused_window_keeps_monitor_frame_rate() {
        assert_eq!(
            Browsers::effective_windowless_frame_rate(120, true, true),
            120
        );
        assert_eq!(
            Browsers::effective_windowless_frame_rate(60, true, true),
            60
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn windowed_frame_reapplies_when_live_view_drifts() {
        let target = (0.0, 0.0, 1492.0, 992.0);
        assert!(Browsers::windowed_frame_should_apply(None, target, target));
        assert!(!Browsers::windowed_frame_should_apply(
            Some(target),
            target,
            target
        ));
        assert!(Browsers::windowed_frame_should_apply(
            Some(target),
            target,
            (0.0, 0.0, 1940.0, 1275.0)
        ));
    }

    #[test]
    fn visible_unfocused_window_is_throttled_but_never_above_monitor() {
        assert_eq!(
            Browsers::effective_windowless_frame_rate(120, true, false),
            BACKGROUND_WINDOWLESS_FRAME_RATE
        );
        // A slow monitor caps the background rate too.
        assert_eq!(
            Browsers::effective_windowless_frame_rate(24, true, false),
            24
        );
    }

    #[test]
    fn hidden_window_drops_to_minimum_frame_rate() {
        assert_eq!(
            Browsers::effective_windowless_frame_rate(120, false, true),
            HIDDEN_WINDOWLESS_FRAME_RATE
        );
        assert_eq!(
            Browsers::effective_windowless_frame_rate(120, false, false),
            HIDDEN_WINDOWLESS_FRAME_RATE
        );
    }

    #[test]
    #[allow(clippy::unnecessary_cast)]
    fn test_modifiers_from_mouse_buttons() {
        let buttons = vec![&MouseButton::Left, &MouseButton::Right];
        let modifiers = modifiers_from_mouse_buttons(buttons);
        assert_eq!(
            modifiers,
            cef_dll_sys::cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0 as u32
                | cef_dll_sys::cef_event_flags_t::EVENTFLAG_RIGHT_MOUSE_BUTTON.0 as u32
        );
    }

    #[test]
    #[allow(clippy::unnecessary_cast)]
    fn native_mouse_buttons_map_to_cef_modifiers() {
        let modifiers = modifiers_from_native_mouse_buttons(NativeMouseButtons {
            left: true,
            right: false,
            middle: true,
        });
        assert_eq!(
            modifiers,
            cef_dll_sys::cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0 as u32
                | cef_dll_sys::cef_event_flags_t::EVENTFLAG_MIDDLE_MOUSE_BUTTON.0 as u32
        );
    }

    #[test]
    fn osr_frame_rate_uses_display_refresh_millihertz() {
        assert_eq!(
            windowless_frame_rate_from_refresh_millihertz(Some(60_000)),
            60
        );
        assert_eq!(
            windowless_frame_rate_from_refresh_millihertz(Some(119_880)),
            DEFAULT_WINDOWLESS_FRAME_RATE
        );
        assert_eq!(
            windowless_frame_rate_from_refresh_millihertz(Some(144_000)),
            144
        );
    }

    #[test]
    fn osr_frame_rate_falls_back_to_120hz_when_refresh_unknown() {
        assert_eq!(
            windowless_frame_rate_from_refresh_millihertz(None),
            DEFAULT_WINDOWLESS_FRAME_RATE
        );
    }

    #[test]
    fn osr_frame_rate_never_sets_cef_below_minimum() {
        assert_eq!(windowless_frame_rate_from_refresh_millihertz(Some(0)), 1);
    }

    #[test]
    fn osr_frame_interval_uses_display_refresh_millihertz() {
        assert_eq!(
            windowless_frame_interval_from_refresh_millihertz(Some(60_000)),
            Duration::from_nanos(16_666_666)
        );
        assert!(
            windowless_frame_interval_from_refresh_millihertz(Some(144_000))
                < Duration::from_millis(8)
        );
    }

    #[test]
    fn corner_cover_radius_clamps_narrow_bounds_and_rejects_empty() {
        assert_eq!(
            Browsers::corner_cover_radius(true, 12.0, 100.0, 80.0),
            Some(12.0)
        );
        assert_eq!(
            Browsers::corner_cover_radius(true, 12.0, 10.0, 80.0),
            Some(5.0)
        );
        assert_eq!(
            Browsers::corner_cover_radius(true, 12.0, 100.0, 8.0),
            Some(4.0)
        );
        assert_eq!(Browsers::corner_cover_radius(true, 12.0, 0.0, 80.0), None);
        assert_eq!(Browsers::corner_cover_radius(true, 12.0, -5.0, 80.0), None);
        assert_eq!(
            Browsers::corner_cover_radius(true, f64::NAN, 100.0, 80.0),
            None
        );
        assert_eq!(
            Browsers::corner_cover_radius(false, 12.0, 100.0, 80.0),
            None
        );
    }
}
