use crate::browser_process::life_span_handler::{WebviewPopupEvent, WebviewPopupSenderInner};
use crate::browser_process::renderer_handler::TextureWake;
use crate::util::IntoString;
use bevy::prelude::Entity;
use cef::rc::{Rc, RcImpl};
use cef::{
    Browser, CefString, Frame, ImplFrame, ImplRequest, ImplRequestHandler, Request, RequestHandler,
    TerminationStatus, WindowOpenDisposition, WrapRequestHandler, sys,
};
use std::os::raw::c_int;

#[derive(Clone, Debug)]
pub struct WebviewRendererTerminatedEvent {
    pub webview: Entity,
    pub status: u32,
    pub error_code: i32,
    pub error: String,
}

pub type WebviewRendererTerminatedSenderInner =
    async_channel::Sender<WebviewRendererTerminatedEvent>;

pub struct RequestHandlerBuilder {
    object: *mut RcImpl<sys::_cef_request_handler_t, Self>,
    webview: Entity,
    tx: WebviewPopupSenderInner,
    renderer_terminated_tx: WebviewRendererTerminatedSenderInner,
    wake: Option<TextureWake>,
}

impl RequestHandlerBuilder {
    pub fn build(
        webview: Entity,
        tx: WebviewPopupSenderInner,
        renderer_terminated_tx: WebviewRendererTerminatedSenderInner,
        wake: Option<TextureWake>,
    ) -> RequestHandler {
        RequestHandler::new(Self {
            object: core::ptr::null_mut(),
            webview,
            tx,
            renderer_terminated_tx,
            wake,
        })
    }
}

impl Rc for RequestHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            core::mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for RequestHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            webview: self.webview,
            tx: self.tx.clone(),
            renderer_terminated_tx: self.renderer_terminated_tx.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl WrapRequestHandler for RequestHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_request_handler_t, Self>) {
        self.object = object;
    }
}

impl ImplRequestHandler for RequestHandlerBuilder {
    fn on_before_browse(
        &self,
        _browser: Option<&mut Browser>,
        frame: Option<&mut Frame>,
        request: Option<&mut Request>,
        _user_gesture: c_int,
        is_redirect: c_int,
    ) -> c_int {
        let Some(request) = request else {
            return 0;
        };
        let target = request.url().into_string();
        let target_lower = target.trim().to_ascii_lowercase();
        let target_is_privileged = target_lower.starts_with("vmux://")
            || target_lower.starts_with("file://")
            || target_lower.starts_with("git://")
            || target_lower.starts_with("chrome-extension://");
        if !target_is_privileged {
            return 0;
        }
        let Some(frame) = frame else {
            return 0;
        };
        let is_subframe = frame.is_main() == 0;
        let source = frame.url().into_string();
        let source_lower = source.trim().to_ascii_lowercase();
        let source_is_trusted = source_lower.starts_with("vmux://")
            || source_lower.starts_with("chrome-extension://")
            || source_lower.starts_with("file://")
            || source_lower.starts_with("git://");
        if is_subframe
            && !source_lower.starts_with("vmux://")
            && !source_lower.starts_with("chrome-extension://")
        {
            bevy::log::warn!(
                webview = ?self.webview,
                source = %source,
                target = %target,
                "blocked subframe navigation to privileged scheme"
            );
            return 1;
        }
        if !source_is_trusted {
            let transition = request.transition_type().get_raw();
            let base_transition = transition & 0xFF;
            // Allow explicit host/address-bar loads (TT_EXPLICIT = 1, TT_AUTO_TOPLEVEL = 6) when not a redirect.
            let host_initiated = is_redirect == 0 && (base_transition == 1 || base_transition == 6);
            if !host_initiated {
                bevy::log::warn!(
                    webview = ?self.webview,
                    source = %source,
                    target = %target,
                    transition,
                    is_redirect,
                    "blocked web navigation to privileged scheme"
                );
                return 1;
            }
        }
        0
    }

    fn on_open_urlfrom_tab(
        &self,
        _browser: Option<&mut Browser>,
        _frame: Option<&mut Frame>,
        target_url: Option<&CefString>,
        _target_disposition: WindowOpenDisposition,
        _user_gesture: c_int,
    ) -> c_int {
        let url = target_url.map(|u| u.to_string()).unwrap_or_default();
        let _ = self.tx.send_blocking(WebviewPopupEvent {
            webview: self.webview,
            target_url: url,
        });
        if let Some(wake) = &self.wake {
            wake();
        }
        1
    }

    fn on_render_process_terminated(
        &self,
        _browser: Option<&mut Browser>,
        status: TerminationStatus,
        error_code: c_int,
        error_string: Option<&CefString>,
    ) {
        let error_string = error_string.map(CefString::to_string).unwrap_or_default();
        bevy::log::warn!(
            "CEF renderer terminated for {:?}: status={} error_code={} error={}",
            self.webview,
            status.get_raw(),
            error_code,
            error_string
        );
        let _ = self
            .renderer_terminated_tx
            .send_blocking(WebviewRendererTerminatedEvent {
                webview: self.webview,
                status: status.get_raw(),
                error_code,
                error: error_string,
            });
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn get_raw(&self) -> *mut sys::_cef_request_handler_t {
        self.object.cast()
    }
}
