use std::cell::{Cell, RefCell};
use std::mem;
use std::os::raw::c_int;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy_ecs::prelude::{Entity, World};
use bevy_input::mouse::MouseButton;
use bevy_math::Vec2;
use cef::rc::ConvertReturnValue;
use cef::{Browser, BrowserHost};
use cef_dll_sys::{_cef_browser_host_t, _cef_browser_t, cef_base_ref_counted_t, cef_event_flags_t};
use vmux_ecs::channel::ChannelSender;

use crate::browser_process::client_handler::BinIpcContext;
use crate::embedded_page::{EmbeddedPageEnvConfig, ExtensionFreeContext, SchemeRoute};

use super::input::{
    BACKGROUND_WINDOWLESS_FRAME_RATE, DEFAULT_WINDOWLESS_FRAME_RATE, HIDDEN_WINDOWLESS_FRAME_RATE,
    MAX_CEF_WHEEL_DELTA, NativeMouseButtons, cef_mouse_wheel_event,
    effective_windowless_frame_rate, modifiers_from_mouse_buttons,
    modifiers_from_native_mouse_buttons, windowless_frame_interval_from_refresh_millihertz,
    windowless_frame_rate_from_refresh_millihertz,
};
use super::{Browsers, WebviewBrowser, has_browser};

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
    if let Ok(mut guard) = this.log.lock() {
        guard.force_closes.push((this.entity, force_close != 0));
    }
}

unsafe extern "C" fn host_close_dev_tools(self_: *mut _cef_browser_host_t) {
    let this = unsafe { &*(self_ as *mut FakeBrowserHost) };
    if let Ok(mut guard) = this.log.lock() {
        guard.devtools_closed += 1;
    }
}

pub(crate) fn insert_fake_browser_for_test(
    browsers: &mut Browsers,
    webview: Entity,
    log: Arc<Mutex<FakeCloseLog>>,
) {
    let mut raw_browser: _cef_browser_t = unsafe { mem::zeroed() };
    raw_browser.base.size = size_of::<_cef_browser_t>();
    raw_browser.base.add_ref = Some(browser_add_ref);
    raw_browser.base.release = Some(browser_release);
    let browser_ptr = Box::into_raw(Box::new(FakeBrowser {
        raw: raw_browser,
        refs: AtomicUsize::new(1),
    }));
    let client: Browser = (browser_ptr as *mut _cef_browser_t).wrap_result();

    let mut raw_host: _cef_browser_host_t = unsafe { mem::zeroed() };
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

    let (popup_tx, _) = ChannelSender::unbounded();
    let (eval_tx, _) = ChannelSender::unbounded();
    let entry = WebviewBrowser {
        client,
        host,
        size: Rc::new(Cell::new(Vec2::ONE)),
        device_scale: Rc::new(Cell::new(1.0)),
        windowless_frame_rate: Cell::new(DEFAULT_WINDOWLESS_FRAME_RATE),
        hidden: Cell::new(false),
        last_mouse_move: Cell::new(None),
        last_renderer_focus: Cell::new(None),
        windowed: false,
        bin_ipc_context: BinIpcContext::from((1, "https://example.com/", false)),
        allow_native_focus: false,
        webview_popup_sender: popup_tx,
        eval_tx,
        devtools_observer: RefCell::new(None),
        texture_wake: None,
        platform: Default::default(),
    };
    browsers.browsers.insert(webview, entry);
}

#[test]
fn close_all_force_closes_every_tracked_browser_and_devtools() {
    let mut world = World::new();
    let first = world.spawn_empty().id();
    let second = world.spawn_empty().id();
    let log = Arc::new(Mutex::new(FakeCloseLog::default()));
    let mut browsers = Browsers::default();
    insert_fake_browser_for_test(&mut browsers, first, Arc::clone(&log));
    insert_fake_browser_for_test(&mut browsers, second, Arc::clone(&log));

    let closed = super::close_all_browsers(&mut browsers);

    assert_eq!(closed.len(), 2);
    assert!(closed.contains(&first));
    assert!(closed.contains(&second));
    assert!(!has_browser(&browsers, first));
    assert!(!has_browser(&browsers, second));
    let recorded = log.lock().expect("lock fake close log");
    assert_eq!(recorded.devtools_closed, 2);
    assert_eq!(recorded.force_closes.len(), 2);
    assert!(recorded.force_closes.iter().all(|(_, force)| *force));
    assert!(recorded.force_closes.contains(&(first, true)));
    assert!(recorded.force_closes.contains(&(second, true)));
}

#[test]
fn registered_extension_free_scheme_route_selects_extension_free_context() {
    let default_cfg = EmbeddedPageEnvConfig::default();
    assert!(!ExtensionFreeContext::from((&default_cfg, "file:///Users/x/Projects/readme.md")).0);

    let cfg = EmbeddedPageEnvConfig {
        scheme_routes: vec![SchemeRoute {
            scheme: "file".to_string(),
            host: "files".to_string(),
            default_document: "files/index.html".to_string(),
            trusted_ipc: true,
            extension_free: true,
            register_handler: true,
            strip_self_host: false,
        }],
        ..default_cfg
    };
    assert!(ExtensionFreeContext::from((&cfg, "file:///Users/x/Projects/readme.md")).0);
    assert!(ExtensionFreeContext::from((&cfg, "file://")).0);
    assert!(!ExtensionFreeContext::from((&cfg, "vmux://layout/")).0);
    assert!(!ExtensionFreeContext::from((&cfg, "https://example.com/")).0);
    assert!(!ExtensionFreeContext::from((&cfg, "http://example.com/")).0);
    assert!(!ExtensionFreeContext::from((&cfg, "about:blank")).0);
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
        cef_mouse_wheel_event(Vec2::new(12.0, 34.0), Vec2::new(f32::MAX, -f32::MAX))
            .expect("clamped wheel event");
    assert_eq!(delta_x, MAX_CEF_WHEEL_DELTA as i32);
    assert_eq!(delta_y, -(MAX_CEF_WHEEL_DELTA as i32));
}

#[test]
fn focused_window_keeps_monitor_frame_rate() {
    assert_eq!(effective_windowless_frame_rate(120, true, true), 120);
    assert_eq!(effective_windowless_frame_rate(60, true, true), 60);
}

#[test]
fn visible_unfocused_window_is_throttled_but_never_above_monitor() {
    assert_eq!(
        effective_windowless_frame_rate(120, true, false),
        BACKGROUND_WINDOWLESS_FRAME_RATE
    );
    assert_eq!(effective_windowless_frame_rate(24, true, false), 24);
}

#[test]
fn hidden_window_drops_to_minimum_frame_rate() {
    assert_eq!(
        effective_windowless_frame_rate(120, false, true),
        HIDDEN_WINDOWLESS_FRAME_RATE
    );
    assert_eq!(
        effective_windowless_frame_rate(120, false, false),
        HIDDEN_WINDOWLESS_FRAME_RATE
    );
}

#[test]
fn test_modifiers_from_mouse_buttons() {
    let buttons = vec![&MouseButton::Left, &MouseButton::Right];
    let modifiers = modifiers_from_mouse_buttons(buttons);
    assert_eq!(
        modifiers,
        cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0
            | cef_event_flags_t::EVENTFLAG_RIGHT_MOUSE_BUTTON.0
    );
}

#[test]
fn native_mouse_buttons_map_to_cef_modifiers() {
    let modifiers = modifiers_from_native_mouse_buttons(NativeMouseButtons {
        left: true,
        right: false,
        middle: true,
    });
    assert_eq!(
        modifiers,
        cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0
            | cef_event_flags_t::EVENTFLAG_MIDDLE_MOUSE_BUTTON.0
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
        windowless_frame_interval_from_refresh_millihertz(Some(144_000)) < Duration::from_millis(8)
    );
}
