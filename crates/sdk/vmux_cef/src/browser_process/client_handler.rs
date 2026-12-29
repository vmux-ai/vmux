use std::cell::RefCell;
use std::mem;
use std::os::raw::c_int;
use std::ptr;
use std::rc::Rc as StdRc;

use cef::rc::{Rc, RcImpl};
use cef::{
    Browser, Client, ContextMenuHandler, DisplayHandler, FocusHandler, FocusSource, Frame,
    ImplClient, ImplFocusHandler, ImplFrame, ImplProcessMessage, LifeSpanHandler, LoadHandler,
    PermissionHandler, ProcessId, ProcessMessage, RenderHandler, RequestHandler, WrapClient,
    WrapFocusHandler, sys,
};

pub use bin_emit_event_handler::{
    BinDocumentContextHandler, BinEmitEventHandler, BinIpcBlocked, BinIpcContext, BinIpcEpoch,
    BinIpcEventRaw, BinIpcNavigationRevision, BinIpcSurfaceGeneration,
};
pub(crate) use bin_emit_event_handler::{BinIpcAuthorityToken, BinIpcBlockUpdate};
pub use history_swipe_handler::{HistorySwipeDirection, HistorySwipeHandler, HistorySwipeRaw};
pub use js_emit_event_handler::{IpcEventRaw, JsEmitEventHandler};
pub use snapshot_result_handler::{SnapshotResultHandler, SnapshotResultRaw};

use crate::browser_process::ContextMenuHandlerBuilder;
use crate::browser_process::renderer_handler::TextureWake;
use crate::embedded_page::{
    EmbeddedPageEnvConfig, ipc_allowed_browser_with, is_bridge_allowed_origin_with,
};
use crate::render_process::render_process_handler::{
    PROCESS_MESSAGE_BIN_DOCUMENT_CONTEXT, PROCESS_MESSAGE_BIN_JS_EMIT,
    PROCESS_MESSAGE_HISTORY_SWIPE, PROCESS_MESSAGE_JS_EMIT, PROCESS_MESSAGE_SNAPSHOT_RESULT,
};
use crate::v8::cef_string_into_string;

mod bin_emit_event_handler;
mod history_swipe_handler;
mod js_emit_event_handler;
mod snapshot_result_handler;

pub struct FocusCanceler {
    object: *mut RcImpl<sys::cef_focus_handler_t, Self>,
    wake: Option<TextureWake>,
}

impl FocusCanceler {
    pub fn build(wake: Option<TextureWake>) -> FocusHandler {
        FocusHandler::new(Self {
            object: ptr::null_mut(),
            wake,
        })
    }
}

impl Rc for FocusCanceler {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for FocusCanceler {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            wake: self.wake.clone(),
        }
    }
}

impl WrapFocusHandler for FocusCanceler {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::cef_focus_handler_t, Self>) {
        self.object = object;
    }
}

impl ImplFocusHandler for FocusCanceler {
    fn on_set_focus(&self, _browser: Option<&mut Browser>, _source: FocusSource) -> c_int {
        1
    }

    fn on_got_focus(&self, _browser: Option<&mut Browser>) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    #[inline]
    fn get_raw(&self) -> *mut sys::cef_focus_handler_t {
        self.object.cast()
    }
}

pub(crate) struct HandledClientMessage;

#[derive(Default)]
pub struct ClientMessageHandlers {
    pub js_emit: Option<JsEmitEventHandler>,
    pub bin_document: Option<BinDocumentContextHandler>,
    pub bin_emit: Option<BinEmitEventHandler>,
    pub history_swipe: Option<HistorySwipeHandler>,
    pub snapshot_result: Option<SnapshotResultHandler>,
}

pub struct ClientHandlerBuilder {
    object: *mut RcImpl<sys::cef_client_t, Self>,
    render_handler: RenderHandler,
    context_menu_handler: ContextMenuHandler,
    message_handlers: StdRc<ClientMessageHandlers>,
    embedded_config: StdRc<RefCell<EmbeddedPageEnvConfig>>,
    display_handler: Option<DisplayHandler>,
    load_handler: Option<LoadHandler>,
    life_span_handler: Option<LifeSpanHandler>,
    request_handler: Option<RequestHandler>,
    permission_handler: Option<PermissionHandler>,
    focus_handler: Option<FocusHandler>,
    wake: Option<TextureWake>,
}

impl ClientHandlerBuilder {
    pub fn new(
        render_handler: RenderHandler,
        embedded_config: StdRc<RefCell<EmbeddedPageEnvConfig>>,
    ) -> Self {
        Self {
            object: ptr::null_mut(),
            render_handler,
            context_menu_handler: ContextMenuHandler::from(ContextMenuHandlerBuilder::default()),
            message_handlers: StdRc::new(ClientMessageHandlers::default()),
            embedded_config,
            display_handler: None,
            load_handler: None,
            life_span_handler: None,
            request_handler: None,
            permission_handler: None,
            focus_handler: None,
            wake: None,
        }
    }

    pub fn with_wake(mut self, wake: Option<TextureWake>) -> Self {
        self.wake = wake;
        self
    }

    pub fn with_focus_handler(mut self, focus_handler: FocusHandler) -> Self {
        self.focus_handler = Some(focus_handler);
        self
    }

    pub fn with_display_handler(mut self, display_handler: DisplayHandler) -> Self {
        self.display_handler = Some(display_handler);
        self
    }

    pub fn with_load_handler(mut self, load_handler: LoadHandler) -> Self {
        self.load_handler = Some(load_handler);
        self
    }

    pub fn with_life_span_handler(mut self, life_span_handler: LifeSpanHandler) -> Self {
        self.life_span_handler = Some(life_span_handler);
        self
    }

    pub fn with_request_handler(mut self, request_handler: RequestHandler) -> Self {
        self.request_handler = Some(request_handler);
        self
    }

    pub fn with_permission_handler(mut self, permission_handler: PermissionHandler) -> Self {
        self.permission_handler = Some(permission_handler);
        self
    }

    pub fn with_message_handlers(mut self, handlers: ClientMessageHandlers) -> Self {
        self.message_handlers = StdRc::new(handlers);
        self
    }

    pub fn build(self) -> Client {
        Client::new(self)
    }
}

impl Rc for ClientHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl WrapClient for ClientHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::cef_client_t, Self>) {
        self.object = object;
    }
}

impl Clone for ClientHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            render_handler: self.render_handler.clone(),
            context_menu_handler: self.context_menu_handler.clone(),
            message_handlers: StdRc::clone(&self.message_handlers),
            embedded_config: StdRc::clone(&self.embedded_config),
            display_handler: self.display_handler.clone(),
            load_handler: self.load_handler.clone(),
            life_span_handler: self.life_span_handler.clone(),
            request_handler: self.request_handler.clone(),
            permission_handler: self.permission_handler.clone(),
            focus_handler: self.focus_handler.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl ImplClient for ClientHandlerBuilder {
    fn render_handler(&self) -> Option<RenderHandler> {
        Some(self.render_handler.clone())
    }

    fn display_handler(&self) -> Option<DisplayHandler> {
        self.display_handler.clone()
    }

    fn load_handler(&self) -> Option<LoadHandler> {
        self.load_handler.clone()
    }

    fn life_span_handler(&self) -> Option<LifeSpanHandler> {
        self.life_span_handler.clone()
    }

    fn request_handler(&self) -> Option<RequestHandler> {
        self.request_handler.clone()
    }

    fn permission_handler(&self) -> Option<PermissionHandler> {
        self.permission_handler.clone()
    }

    fn focus_handler(&self) -> Option<FocusHandler> {
        self.focus_handler.clone()
    }

    fn on_process_message_received(
        &self,
        browser: Option<&mut Browser>,
        frame: Option<&mut Frame>,
        _: ProcessId,
        message: Option<&mut ProcessMessage>,
    ) -> c_int {
        let (Some(message), Some(browser), Some(frame)) = (message, browser, frame) else {
            return 1;
        };
        let name = cef_string_into_string(message.name());
        let url = cef_string_into_string(frame.url());
        let is_snapshot_result = name == PROCESS_MESSAGE_SNAPSHOT_RESULT;
        let is_history_swipe = name == PROCESS_MESSAGE_HISTORY_SWIPE;
        if !is_snapshot_result && frame.is_main() == 0 {
            return 1;
        }
        let config = self.embedded_config.borrow();
        if !is_snapshot_result && !is_history_swipe && !ipc_allowed_browser_with(&url, &config) {
            return 1;
        }
        if !is_snapshot_result
            && !is_history_swipe
            && is_bridge_allowed_origin_with(&url, &config)
            && name != PROCESS_MESSAGE_JS_EMIT
        {
            return 1;
        }
        drop(config);
        let args = message.argument_list();
        let handled = match name.as_str() {
            PROCESS_MESSAGE_JS_EMIT => self
                .message_handlers
                .js_emit
                .as_ref()
                .map(|handler| HandledClientMessage::from((handler, browser, frame, args)))
                .is_some(),
            PROCESS_MESSAGE_BIN_DOCUMENT_CONTEXT => self
                .message_handlers
                .bin_document
                .as_ref()
                .map(|handler| HandledClientMessage::from((handler, browser, frame, args)))
                .is_some(),
            PROCESS_MESSAGE_BIN_JS_EMIT => self
                .message_handlers
                .bin_emit
                .as_ref()
                .map(|handler| HandledClientMessage::from((handler, browser, frame, args)))
                .is_some(),
            PROCESS_MESSAGE_HISTORY_SWIPE => self
                .message_handlers
                .history_swipe
                .as_ref()
                .map(|handler| HandledClientMessage::from((handler, browser, frame, args)))
                .is_some(),
            PROCESS_MESSAGE_SNAPSHOT_RESULT => self
                .message_handlers
                .snapshot_result
                .as_ref()
                .map(|handler| HandledClientMessage::from((handler, browser, frame, args)))
                .is_some(),
            _ => false,
        };
        if handled && let Some(wake) = &self.wake {
            wake();
        }
        1
    }

    #[inline]
    fn get_raw(&self) -> *mut sys::_cef_client_t {
        self.object.cast()
    }
}
