use std::time::Duration;

use bevy_ecs::prelude::Entity;
use bevy_input::mouse::MouseButton;
use bevy_math::Vec2;
use cef::{
    BrowserHost, CompositionUnderline, ImplBrowser, ImplBrowserHost, MouseButtonType, Range,
};
use cef_dll_sys::{cef_event_flags_t, cef_mouse_button_type_t};

use super::{Browsers, WebviewBrowser};

pub const DEFAULT_WINDOWLESS_FRAME_RATE: i32 = 120;
pub const BACKGROUND_WINDOWLESS_FRAME_RATE: i32 = 30;
pub const HIDDEN_WINDOWLESS_FRAME_RATE: i32 = 1;
pub(super) const MAX_CEF_WHEEL_DELTA: f32 = 10_000.0;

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
    pub(super) browser_id: i32,
    pub(super) host: BrowserHost,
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

pub(super) fn cef_mouse_wheel_event(
    position: Vec2,
    delta: Vec2,
) -> Option<(cef::MouseEvent, i32, i32)> {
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

pub fn set_osr_not_hidden(browsers: &Browsers, webview: &Entity) {
    if let Some(browser) = browsers.browsers.get(webview) {
        if browser.windowed {
            return;
        }
        if browser.hidden.replace(false) {
            browser.host.was_hidden(0);
            browser.host.invalidate(cef::PaintElementType::VIEW);
        }
    }
}

pub fn wake_osr_webview(browsers: &Browsers, webview: &Entity) {
    if let Some(browser) = browsers.browsers.get(webview)
        && !browser.windowed
    {
        if browser.hidden.replace(false) {
            browser.host.was_hidden(0);
        }
        browser.host.set_focus(true as _);
        browser.host.invalidate(cef::PaintElementType::VIEW);
    }
}

pub fn set_osr_hidden(browsers: &Browsers, webview: &Entity) {
    if let Some(browser) = browsers.browsers.get(webview) {
        if browser.windowed {
            return;
        }
        if !browser.hidden.replace(true) {
            browser.host.was_hidden(1);
        }
    }
}

pub fn set_all_osr_hidden(browsers: &Browsers) {
    for browser in browsers.browsers.values() {
        if browser.windowed {
            continue;
        }
        if !browser.hidden.replace(true) {
            browser.host.was_hidden(1);
        }
        browser.host.set_focus(false as _);
    }
}

pub fn set_windowless_frame_rate(browsers: &Browsers, webview: &Entity, frame_rate: i32) {
    let frame_rate = normalize_windowless_frame_rate(frame_rate);
    if let Some(browser) = browsers.browsers.get(webview)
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

pub fn sync_osr_focus_to_active_pane(
    browsers: &Browsers,
    active: Option<Entity>,
    auxiliary_osr_focus: &[Entity],
) {
    for browser in browsers.browsers.values() {
        if !browser.windowed {
            browser.host.set_focus(false as _);
        }
    }
    if let Some(active_entity) = active
        && let Some(browser) = browsers.browsers.get(&active_entity)
        && !browser.windowed
    {
        browser.host.set_focus(true as _);
    }
    for &entity in auxiliary_osr_focus {
        if let Some(browser) = browsers.browsers.get(&entity)
            && !browser.windowed
        {
            browser.host.set_focus(true as _);
        }
    }
    if let Some(active_entity) = active
        && let Some(browser) = browsers.browsers.get(&active_entity)
        && !browser.windowed
    {
        browser.host.set_focus(true as _);
    }
}

pub fn send_mouse_move<'a>(
    browsers: &Browsers,
    webview: &Entity,
    buttons: impl IntoIterator<Item = &'a MouseButton>,
    position: Vec2,
    mouse_leave: bool,
) {
    if let Some(browser) = browsers.browsers.get(webview) {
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
    browsers: &Browsers,
    webview: &Entity,
    buttons: NativeMouseButtons,
    position: Vec2,
    mouse_leave: bool,
) {
    if let Some(browser) = browsers.browsers.get(webview) {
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
    browsers: &Browsers,
    webview: &Entity,
) -> Option<NativeMouseMovePresenter> {
    let browser = browsers.browsers.get(webview)?;
    (!browser.windowed).then(|| NativeMouseMovePresenter {
        browser_id: browser.client.identifier(),
        host: browser.host.clone(),
    })
}

pub fn send_mouse_click(
    browsers: &Browsers,
    webview: &Entity,
    position: Vec2,
    button: PointerButton,
    mouse_up: bool,
) {
    if let Some(browser) = browsers.browsers.get(webview) {
        let mouse_event = cef::MouseEvent {
            x: position.x as i32,
            y: position.y as i32,
            modifiers: button.event_flag(),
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

pub fn send_mouse_wheel(browsers: &Browsers, webview: &Entity, position: Vec2, delta: Vec2) {
    if let Some(browser) = browsers.browsers.get(webview)
        && let Some((mouse_event, delta_x, delta_y)) = cef_mouse_wheel_event(position, delta)
    {
        browser
            .host
            .send_mouse_wheel_event(Some(&mouse_event), delta_x, delta_y);
    }
}

pub fn resize_browser(browsers: &Browsers, webview: &Entity, size: Vec2, device_scale_factor: f32) {
    if let Some(browser) = browsers.browsers.get(webview) {
        if browser.size.get() == size && browser.device_scale.get() == device_scale_factor {
            return;
        }
        browser.size.set(size);
        browser.device_scale.set(device_scale_factor);
        browser.host.notify_screen_info_changed();
        browser.host.was_resized();
    }
}

pub fn set_ime_composition(browsers: &Browsers, text: &str, cursor_utf16: Option<u32>) {
    for browser in browsers
        .browsers
        .values()
        .filter(|browser| browser.client.focused_frame().is_some())
    {
        set_ime_composition_on(browser, text, cursor_utf16);
    }
}

pub fn set_ime_composition_for(
    browsers: &Browsers,
    webview: &Entity,
    text: &str,
    cursor_utf16: Option<u32>,
) {
    if let Some(browser) = browsers.browsers.get(webview) {
        if !browser.windowed {
            browser.host.set_focus(true as _);
        }
        set_ime_composition_on(browser, text, cursor_utf16);
    }
}

fn set_ime_composition_on(browser: &WebviewBrowser, text: &str, cursor_utf16: Option<u32>) {
    let underlines = make_underlines_for(text, cursor_utf16.map(|index| (index, index)));
    let len = text.encode_utf16().count();
    let selection_range = Range {
        from: len as _,
        to: len as _,
    };
    let replacement_range = ime_caret_range_for();
    browser.host.ime_set_composition(
        Some(&text.into()),
        Some(&underlines),
        Some(&replacement_range),
        Some(&selection_range),
    );
}

pub fn ime_cancel_composition(browsers: &Browsers) {
    for browser in browsers
        .browsers
        .values()
        .filter(|browser| browser.client.focused_frame().is_some())
    {
        browser.host.ime_cancel_composition();
    }
}

pub fn ime_cancel_composition_for(browsers: &Browsers, webview: &Entity) {
    if let Some(browser) = browsers.browsers.get(webview) {
        if !browser.windowed {
            browser.host.set_focus(true as _);
        }
        browser.host.ime_cancel_composition();
    }
}

pub fn ime_finish_composition(browsers: &Browsers, keep_selection: bool) {
    for browser in browsers
        .browsers
        .values()
        .filter(|browser| browser.client.focused_frame().is_some())
    {
        browser.host.ime_finish_composing_text(keep_selection as _);
    }
}

pub fn ime_finish_composition_for(browsers: &Browsers, webview: &Entity, keep_selection: bool) {
    if let Some(browser) = browsers.browsers.get(webview) {
        if !browser.windowed {
            browser.host.set_focus(true as _);
        }
        browser.host.ime_finish_composing_text(keep_selection as _);
    }
}

pub fn set_ime_commit_text(browsers: &Browsers, text: &str) {
    for browser in browsers
        .browsers
        .values()
        .filter(|browser| browser.client.focused_frame().is_some())
    {
        set_ime_commit_text_on(browser, text);
    }
}

pub fn set_ime_commit_text_for(browsers: &Browsers, webview: &Entity, text: &str) {
    if let Some(browser) = browsers.browsers.get(webview) {
        if !browser.windowed {
            browser.host.set_focus(true as _);
        }
        set_ime_commit_text_on(browser, text);
    }
}

fn set_ime_commit_text_on(browser: &WebviewBrowser, text: &str) {
    let replacement_range = ime_caret_range_for();
    browser
        .host
        .ime_commit_text(Some(&text.into()), Some(&replacement_range), 0);
}

#[inline]
fn ime_caret_range_for() -> Range {
    Range {
        from: u32::MAX,
        to: u32::MAX,
    }
}

pub fn modifiers_from_mouse_buttons<'a>(buttons: impl IntoIterator<Item = &'a MouseButton>) -> u32 {
    let mut modifiers = cef_event_flags_t::EVENTFLAG_NONE.0;
    for button in buttons {
        match button {
            MouseButton::Left => modifiers |= cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0,
            MouseButton::Right => modifiers |= cef_event_flags_t::EVENTFLAG_RIGHT_MOUSE_BUTTON.0,
            MouseButton::Middle => modifiers |= cef_event_flags_t::EVENTFLAG_MIDDLE_MOUSE_BUTTON.0,
            _ => {}
        }
    }
    modifiers
}

pub fn modifiers_from_native_mouse_buttons(buttons: NativeMouseButtons) -> u32 {
    let mut modifiers = cef_event_flags_t::EVENTFLAG_NONE.0;
    if buttons.left {
        modifiers |= cef_event_flags_t::EVENTFLAG_LEFT_MOUSE_BUTTON.0;
    }
    if buttons.right {
        modifiers |= cef_event_flags_t::EVENTFLAG_RIGHT_MOUSE_BUTTON.0;
    }
    if buttons.middle {
        modifiers |= cef_event_flags_t::EVENTFLAG_MIDDLE_MOUSE_BUTTON.0;
    }
    modifiers
}

pub fn make_underlines_for(
    text: &str,
    selection_utf16: Option<(u32, u32)>,
) -> Vec<CompositionUnderline> {
    let len16 = text.encode_utf16().count() as u32;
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

pub(super) fn normalize_windowless_frame_rate(frame_rate: i32) -> i32 {
    frame_rate.max(1)
}
