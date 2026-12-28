use std::cell::RefCell;
use std::mem;
use std::os::raw::c_int;
use std::ptr;
use std::rc::Rc as StdRc;

use bevy_ecs::prelude::Entity;
use bevy_log::warn;
use cef::rc::{Rc, RcImpl};
use cef::{
    Browser, Callback, CefString, Frame, ImplFrame, ImplRequest, ImplRequestHandler,
    ImplResourceRequestHandler, ImplResponse, Request, RequestHandler, ResourceRequestHandler,
    ResourceType, Response, ReturnValue, TerminationStatus, UrlrequestStatus,
    WindowOpenDisposition, WrapRequestHandler, WrapResourceRequestHandler, sys,
};
use vmux_channel::ChannelSender;

use crate::browser_process::life_span_handler::{WebviewPopupEvent, WebviewPopupSenderInner};
use crate::browser_process::renderer_handler::TextureWake;
use crate::embedded_page::CefEmbeddedPageEnvConfig;
use crate::v8::cef_string_into_string;

#[derive(Clone, Debug)]
pub struct CefNetworkEvent {
    pub webview: Entity,
    pub url: String,
    pub method: String,
    pub resource_type: String,
    pub status: i32,
    pub status_text: String,
    pub bytes: i64,
    pub failed: bool,
}

pub type CefNetworkSenderInner = ChannelSender<CefNetworkEvent>;

struct NetworkResourceRequestHandler {
    object: *mut RcImpl<sys::_cef_resource_request_handler_t, Self>,
    webview: Entity,
    network_tx: CefNetworkSenderInner,
}

impl NetworkResourceRequestHandler {
    fn build(webview: Entity, network_tx: CefNetworkSenderInner) -> ResourceRequestHandler {
        ResourceRequestHandler::new(Self {
            object: ptr::null_mut(),
            webview,
            network_tx,
        })
    }

    fn resource_type_name(kind: ResourceType) -> &'static str {
        match kind {
            ResourceType::MAIN_FRAME | ResourceType::NAVIGATION_PRELOAD_MAIN_FRAME => "document",
            ResourceType::SUB_FRAME | ResourceType::NAVIGATION_PRELOAD_SUB_FRAME => "subframe",
            ResourceType::STYLESHEET => "stylesheet",
            ResourceType::SCRIPT => "script",
            ResourceType::IMAGE | ResourceType::FAVICON => "image",
            ResourceType::FONT_RESOURCE => "font",
            ResourceType::MEDIA => "media",
            ResourceType::XHR => "xhr",
            ResourceType::WORKER | ResourceType::SHARED_WORKER | ResourceType::SERVICE_WORKER => {
                "worker"
            }
            ResourceType::PREFETCH => "prefetch",
            ResourceType::PING => "ping",
            ResourceType::CSP_REPORT => "csp",
            _ => "other",
        }
    }
}

impl Rc for NetworkResourceRequestHandler {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for NetworkResourceRequestHandler {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            webview: self.webview,
            network_tx: self.network_tx.clone(),
        }
    }
}

impl WrapResourceRequestHandler for NetworkResourceRequestHandler {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_resource_request_handler_t, Self>) {
        self.object = object;
    }
}

impl ImplResourceRequestHandler for NetworkResourceRequestHandler {
    fn on_before_resource_load(
        &self,
        _browser: Option<&mut Browser>,
        _frame: Option<&mut Frame>,
        _request: Option<&mut Request>,
        _callback: Option<&mut Callback>,
    ) -> ReturnValue {
        ReturnValue::CONTINUE
    }

    fn on_resource_load_complete(
        &self,
        _browser: Option<&mut Browser>,
        _frame: Option<&mut Frame>,
        request: Option<&mut Request>,
        response: Option<&mut Response>,
        status: UrlrequestStatus,
        received_content_length: i64,
    ) {
        let Some(request) = request else {
            return;
        };
        let url = cef_string_into_string(request.url());
        let method = cef_string_into_string(request.method());
        let resource_type = Self::resource_type_name(request.resource_type()).to_string();
        let (http_status, status_text) = match response {
            Some(response) => (
                response.status(),
                cef_string_into_string(response.status_text()),
            ),
            None => (0, String::new()),
        };
        let failed = status != UrlrequestStatus::SUCCESS || http_status == 0 || http_status >= 400;
        let _ = self.network_tx.send(CefNetworkEvent {
            webview: self.webview,
            url,
            method,
            resource_type,
            status: http_status,
            status_text,
            bytes: received_content_length.max(0),
            failed,
        });
    }

    fn get_raw(&self) -> *mut sys::_cef_resource_request_handler_t {
        self.object.cast()
    }
}

#[derive(Clone, Debug)]
pub struct WebviewRendererTerminatedEvent {
    pub webview: Entity,
    pub status: u32,
    pub error_code: i32,
    pub error: String,
}

pub type WebviewRendererTerminatedSenderInner = ChannelSender<WebviewRendererTerminatedEvent>;

pub struct RequestHandlerBuilder {
    object: *mut RcImpl<sys::_cef_request_handler_t, Self>,
    webview: Entity,
    tx: WebviewPopupSenderInner,
    renderer_terminated_tx: WebviewRendererTerminatedSenderInner,
    network_tx: CefNetworkSenderInner,
    embedded_config: StdRc<RefCell<CefEmbeddedPageEnvConfig>>,
    wake: Option<TextureWake>,
}

impl RequestHandlerBuilder {
    pub fn build(
        webview: Entity,
        tx: WebviewPopupSenderInner,
        renderer_terminated_tx: WebviewRendererTerminatedSenderInner,
        network_tx: CefNetworkSenderInner,
        embedded_config: StdRc<RefCell<CefEmbeddedPageEnvConfig>>,
        wake: Option<TextureWake>,
    ) -> RequestHandler {
        RequestHandler::new(Self {
            object: ptr::null_mut(),
            webview,
            tx,
            renderer_terminated_tx,
            network_tx,
            embedded_config,
            wake,
        })
    }
}

impl Rc for RequestHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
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
            network_tx: self.network_tx.clone(),
            embedded_config: self.embedded_config.clone(),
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
    fn resource_request_handler(
        &self,
        _browser: Option<&mut Browser>,
        _frame: Option<&mut Frame>,
        _request: Option<&mut Request>,
        _is_navigation: c_int,
        _is_download: c_int,
        _request_initiator: Option<&CefString>,
        _disable_default_handling: Option<&mut c_int>,
    ) -> Option<ResourceRequestHandler> {
        Some(NetworkResourceRequestHandler::build(
            self.webview,
            self.network_tx.clone(),
        ))
    }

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
        let target = cef_string_into_string(request.url());
        let target_lower = target.trim().to_ascii_lowercase();
        let embedded_config = self.embedded_config.borrow();
        let embedded_prefix = embedded_config.scheme_prefix().to_ascii_lowercase();
        let target_has_embedded =
            !embedded_config.scheme.is_empty() && target_lower.starts_with(&embedded_prefix);
        let target_has_route = embedded_config.scheme_routes.iter().any(|route| {
            !route.scheme.is_empty()
                && target_lower.starts_with(&format!("{}://", route.scheme.to_ascii_lowercase()))
        });
        let target_is_privileged = target_has_embedded
            || target_has_route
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
        let source = cef_string_into_string(frame.url());
        let source_lower = source.trim().to_ascii_lowercase();
        let source_has_embedded =
            !embedded_config.scheme.is_empty() && source_lower.starts_with(&embedded_prefix);
        let source_has_route = embedded_config.scheme_routes.iter().any(|route| {
            !route.scheme.is_empty()
                && source_lower.starts_with(&format!("{}://", route.scheme.to_ascii_lowercase()))
        });
        let source_is_trusted = source_has_embedded
            || source_has_route
            || source_lower.starts_with("chrome-extension://")
            || source_lower.starts_with("file://")
            || source_lower.starts_with("git://");
        drop(embedded_config);
        if is_subframe && !source_has_embedded && !source_lower.starts_with("chrome-extension://") {
            warn!(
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
            let host_initiated = is_redirect == 0 && (base_transition == 1 || base_transition == 6);
            if !host_initiated {
                warn!(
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
        let _ = self.tx.send(WebviewPopupEvent {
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
        warn!(
            "CEF renderer terminated for {:?}: status={} error_code={} error={}",
            self.webview,
            status.get_raw(),
            error_code,
            error_string
        );
        let _ = self
            .renderer_terminated_tx
            .send(WebviewRendererTerminatedEvent {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_resource_request_handler_allows_requests_to_continue() {
        let (tx, _rx) = ChannelSender::bounded(1);
        let handler = NetworkResourceRequestHandler {
            object: ptr::null_mut(),
            webview: Entity::PLACEHOLDER,
            network_tx: tx,
        };
        assert_eq!(
            handler.on_before_resource_load(None, None, None, None),
            ReturnValue::CONTINUE
        );
    }
}
