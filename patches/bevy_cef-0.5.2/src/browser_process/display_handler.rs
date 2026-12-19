use async_channel::Sender;
use bevy::log::{error, info, trace, warn};
use bevy::prelude::Entity;
use bevy::window::SystemCursorIcon;
use cef::rc::{ConvertParam, Rc, RcImpl};
use cef::{
    Browser, CefString, CefStringList, CursorInfo, CursorType, Frame, ImplDisplayHandler,
    LogSeverity, WrapDisplayHandler, sys,
};
use cef_dll_sys::{cef_cursor_type_t, cef_log_severity_t};
use std::os::raw::c_int;
use std::ptr;

pub type SystemCursorIconSenderInner = Sender<SystemCursorIcon>;

#[derive(Clone, Debug)]
pub struct WebviewCefStateEvent {
    pub webview: Entity,
    pub url: Option<String>,
    pub title: Option<String>,
    pub favicon_url: Option<String>,
}

pub type WebviewCefStateSenderInner = Sender<WebviewCefStateEvent>;

#[derive(Clone, Debug)]
pub struct CefConsoleEvent {
    pub webview: Entity,
    pub level: String,
    pub text: String,
}

pub type CefConsoleSenderInner = Sender<CefConsoleEvent>;

fn first_favicon_url(icon_urls: Option<&mut CefStringList>) -> Option<String> {
    let list = icon_urls?;
    let raw: *mut cef_dll_sys::_cef_string_list_t = list.into();
    let list_ref = unsafe { raw.as_mut() }?;
    let count = unsafe { cef_dll_sys::cef_string_list_size(list_ref) };
    if count == 0 {
        return None;
    }
    let mut value = unsafe { std::mem::zeroed::<cef_dll_sys::cef_string_t>() };
    if unsafe { cef_dll_sys::cef_string_list_value(list_ref, 0, &mut value) } == 0 {
        return None;
    }
    let url = CefString::from(ptr::from_ref(&value)).to_string();
    unsafe {
        cef_dll_sys::cef_string_utf16_clear(&mut value);
    }
    Some(url)
}

/// ## Reference
///
/// - [`CefDisplayHandler Class Reference`](https://cef-builds.spotifycdn.com/docs/112.3/classCefDisplayHandler.html#af1cc8410a0b1a97166923428d3794636)
pub struct DisplayHandlerBuilder {
    object: *mut RcImpl<sys::cef_display_handler_t, Self>,
    webview: Entity,
    cursor_icon: SystemCursorIconSenderInner,
    cef_tx: WebviewCefStateSenderInner,
    console_tx: CefConsoleSenderInner,
    wake: Option<crate::browser_process::TextureWake>,
}

impl DisplayHandlerBuilder {
    pub fn build(
        webview: Entity,
        cursor_icon: SystemCursorIconSenderInner,
        cef_tx: WebviewCefStateSenderInner,
        console_tx: CefConsoleSenderInner,
        wake: Option<crate::browser_process::TextureWake>,
    ) -> cef::DisplayHandler {
        cef::DisplayHandler::new(Self {
            object: core::ptr::null_mut(),
            webview,
            cursor_icon,
            cef_tx,
            console_tx,
            wake,
        })
    }
}

impl Rc for DisplayHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            core::mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for DisplayHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            webview: self.webview,
            cursor_icon: self.cursor_icon.clone(),
            cef_tx: self.cef_tx.clone(),
            console_tx: self.console_tx.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl WrapDisplayHandler for DisplayHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::cef_display_handler_t, Self>) {
        self.object = object;
    }
}

impl ImplDisplayHandler for DisplayHandlerBuilder {
    fn on_address_change(
        &self,
        _browser: Option<&mut Browser>,
        _frame: Option<&mut Frame>,
        url: Option<&CefString>,
    ) {
        let url = url.map(|u| u.to_string());
        let _ = self.cef_tx.send_blocking(WebviewCefStateEvent {
            webview: self.webview,
            url,
            title: None,
            favicon_url: None,
        });
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
        let title = title.map(|t| t.to_string());
        let _ = self.cef_tx.send_blocking(WebviewCefStateEvent {
            webview: self.webview,
            url: None,
            title,
            favicon_url: None,
        });
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn on_favicon_urlchange(
        &self,
        _browser: Option<&mut Browser>,
        icon_urls: Option<&mut CefStringList>,
    ) {
        let favicon_url = first_favicon_url(icon_urls);
        let _ = self.cef_tx.send_blocking(WebviewCefStateEvent {
            webview: self.webview,
            url: None,
            title: None,
            favicon_url,
        });
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn on_console_message(
        &self,
        _: Option<&mut Browser>,
        level: LogSeverity,
        message: Option<&CefString>,
        source: Option<&CefString>,
        line: c_int,
    ) -> c_int {
        let message = format!(
            "{}\nline:{line}\n{}",
            source.map(|s| s.to_string()).unwrap_or_default(),
            message.map(|m| m.to_string()).unwrap_or_default()
        );
        let raw_level = level.into_raw();
        let level_name = match raw_level {
            cef_log_severity_t::LOGSEVERITY_ERROR => {
                error!("{message}");
                "error"
            }
            cef_log_severity_t::LOGSEVERITY_WARNING => {
                warn!("{message}");
                "warn"
            }
            cef_log_severity_t::LOGSEVERITY_VERBOSE => {
                trace!("{message}");
                "debug"
            }
            _ => {
                info!("{message}");
                "info"
            }
        };
        let _ = self.console_tx.try_send(CefConsoleEvent {
            webview: self.webview,
            level: level_name.to_string(),
            text: message,
        });
        1
    }

    fn on_cursor_change(
        &self,
        _browser: Option<&mut Browser>,
        #[cfg(target_os = "macos")] _cursor: *mut u8,
        #[cfg(target_os = "windows")] _cursor: *mut cef_dll_sys::HICON__,
        #[cfg(target_os = "linux")] _cursor: u64,
        type_: CursorType,
        _: Option<&CursorInfo>,
    ) -> c_int {
        let _ = self
            .cursor_icon
            .send_blocking(to_system_cursor_icon(type_.into_raw()));
        if let Some(wake) = &self.wake {
            wake();
        }
        1
    }

    #[inline]
    fn get_raw(&self) -> *mut sys::cef_display_handler_t {
        self.object.cast()
    }
}

pub fn to_system_cursor_icon(cursor_type: cef_dll_sys::cef_cursor_type_t) -> SystemCursorIcon {
    match cursor_type {
        cef_cursor_type_t::CT_POINTER => SystemCursorIcon::Default,
        cef_cursor_type_t::CT_CROSS => SystemCursorIcon::Crosshair,
        cef_cursor_type_t::CT_HAND => SystemCursorIcon::Pointer,
        cef_cursor_type_t::CT_IBEAM => SystemCursorIcon::Text,
        cef_cursor_type_t::CT_WAIT => SystemCursorIcon::Wait,
        cef_cursor_type_t::CT_HELP => SystemCursorIcon::Help,
        cef_cursor_type_t::CT_EASTRESIZE => SystemCursorIcon::EResize,
        cef_cursor_type_t::CT_NORTHRESIZE => SystemCursorIcon::NResize,
        cef_cursor_type_t::CT_NORTHEASTRESIZE => SystemCursorIcon::NeResize,
        cef_cursor_type_t::CT_NORTHWESTRESIZE => SystemCursorIcon::NwResize,
        cef_cursor_type_t::CT_SOUTHRESIZE => SystemCursorIcon::SResize,
        cef_cursor_type_t::CT_SOUTHEASTRESIZE => SystemCursorIcon::SeResize,
        cef_cursor_type_t::CT_SOUTHWESTRESIZE => SystemCursorIcon::SwResize,
        cef_cursor_type_t::CT_WESTRESIZE => SystemCursorIcon::WResize,
        cef_cursor_type_t::CT_NORTHSOUTHRESIZE => SystemCursorIcon::NsResize,
        cef_cursor_type_t::CT_EASTWESTRESIZE => SystemCursorIcon::EwResize,
        cef_cursor_type_t::CT_NORTHEASTSOUTHWESTRESIZE => SystemCursorIcon::NeswResize,
        cef_cursor_type_t::CT_NORTHWESTSOUTHEASTRESIZE => SystemCursorIcon::NwseResize,
        cef_cursor_type_t::CT_COLUMNRESIZE => SystemCursorIcon::ColResize,
        cef_cursor_type_t::CT_ROWRESIZE => SystemCursorIcon::RowResize,
        cef_cursor_type_t::CT_MIDDLEPANNING => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_EASTPANNING => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_NORTHPANNING => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_NORTHEASTPANNING => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_NORTHWESTPANNING => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_SOUTHPANNING => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_SOUTHEASTPANNING => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_SOUTHWESTPANNING => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_WESTPANNING => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_MOVE => SystemCursorIcon::Move,
        cef_cursor_type_t::CT_VERTICALTEXT => SystemCursorIcon::VerticalText,
        cef_cursor_type_t::CT_CELL => SystemCursorIcon::Cell,
        cef_cursor_type_t::CT_CONTEXTMENU => SystemCursorIcon::ContextMenu,
        cef_cursor_type_t::CT_ALIAS => SystemCursorIcon::Alias,
        cef_cursor_type_t::CT_PROGRESS => SystemCursorIcon::Progress,
        cef_cursor_type_t::CT_NODROP => SystemCursorIcon::NoDrop,
        cef_cursor_type_t::CT_COPY => SystemCursorIcon::Copy,
        cef_cursor_type_t::CT_NONE => SystemCursorIcon::Default,
        cef_cursor_type_t::CT_NOTALLOWED => SystemCursorIcon::NotAllowed,
        cef_cursor_type_t::CT_ZOOMIN => SystemCursorIcon::ZoomIn,
        cef_cursor_type_t::CT_ZOOMOUT => SystemCursorIcon::ZoomOut,
        cef_cursor_type_t::CT_GRAB => SystemCursorIcon::Grab,
        cef_cursor_type_t::CT_GRABBING => SystemCursorIcon::Grabbing,
        cef_cursor_type_t::CT_MIDDLE_PANNING_VERTICAL => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_MIDDLE_PANNING_HORIZONTAL => SystemCursorIcon::AllScroll,
        cef_cursor_type_t::CT_CUSTOM => SystemCursorIcon::Default,
        cef_cursor_type_t::CT_DND_NONE => SystemCursorIcon::Default,
        cef_cursor_type_t::CT_DND_MOVE => SystemCursorIcon::Move,
        cef_cursor_type_t::CT_DND_COPY => SystemCursorIcon::Copy,
        cef_cursor_type_t::CT_DND_LINK => SystemCursorIcon::Alias,
        cef_cursor_type_t::CT_NUM_VALUES => SystemCursorIcon::Default,
        _ => SystemCursorIcon::Default,
    }
}
