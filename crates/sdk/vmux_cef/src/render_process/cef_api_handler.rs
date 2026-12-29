use std::cell::RefCell;
use std::mem;
use std::os::raw::c_int;
use std::ptr;
use std::rc::Rc as StdRc;
use std::slice;

use cef::rc::{Rc, RcImpl};
use cef::{
    CefString, ImplBrowser, ImplFrame, ImplListValue, ImplProcessMessage, ImplV8Context,
    ImplV8Handler, ImplV8Value, ProcessId, V8Value, WrapV8Handler, binary_value_create,
    process_message_create, sys, v8_context_get_current_context,
};
use cef_dll_sys::cef_process_id_t;

use crate::embedded_page::{has_embedded_scheme_with, ipc_allowed_browser_with};
use crate::render_process::registry::{
    ListenerRegistration, RenderProcessState, current_bin_document_token,
};
use crate::render_process::render_process_handler::{
    PROCESS_MESSAGE_BIN_JS_EMIT, PROCESS_MESSAGE_HISTORY_SWIPE, PROCESS_MESSAGE_JS_EMIT,
};
use crate::v8::{cef_string_into_string, v8_value_to_json};

const MAX_BIN_IPC_PAYLOAD_BYTES: usize = 64 * 1024 * 1024;

pub struct ApiHandler {
    object: *mut RcImpl<sys::_cef_v8_handler_t, Self>,
    state: StdRc<RefCell<RenderProcessState>>,
}

impl From<StdRc<RefCell<RenderProcessState>>> for ApiHandler {
    fn from(state: StdRc<RefCell<RenderProcessState>>) -> Self {
        Self {
            object: ptr::null_mut(),
            state,
        }
    }
}

impl Rc for ApiHandler {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl WrapV8Handler for ApiHandler {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_v8_handler_t, Self>) {
        self.object = object;
    }
}

impl Clone for ApiHandler {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            state: StdRc::clone(&self.state),
        }
    }
}

impl ImplV8Handler for ApiHandler {
    fn execute(
        &self,
        name: Option<&CefString>,
        _object: Option<&mut V8Value>,
        arguments: Option<&[Option<V8Value>]>,
        _ret: Option<&mut Option<V8Value>>,
        _exception: Option<&mut CefString>,
    ) -> c_int {
        let Some(name) = name else { return 0 };
        match name.to_string().as_str() {
            "__cef_emit" => execute_emit(&self.state, arguments),
            "__cef_listen" => execute_listen(&self.state, arguments),
            "__cef_bin_emit" => execute_bin_emit(&self.state, arguments),
            "__cef_history_swipe" => execute_history_swipe(arguments),
            _ => 0,
        }
    }

    #[inline]
    fn get_raw(&self) -> *mut sys::_cef_v8_handler_t {
        self.object.cast()
    }
}

fn execute_history_swipe(arguments: Option<&[Option<V8Value>]>) -> c_int {
    let Some(context) = v8_context_get_current_context() else {
        return 0;
    };
    let Some(frame) = context.frame() else {
        return 0;
    };
    if frame.is_main() == 0 {
        return 1;
    }
    let Some(arguments) = arguments else {
        return 1;
    };
    let Some(Some(direction)) = arguments.first() else {
        return 1;
    };
    let Some(Some(token)) = arguments.get(1) else {
        return 1;
    };
    if direction.is_string() == 0 || token.is_string() == 0 {
        return 1;
    }
    let direction = cef_string_into_string(direction.string_value());
    let token = cef_string_into_string(token.string_value());
    if !matches!(direction.as_str(), "back" | "forward")
        || token.len() != 32
        || !token.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return 1;
    }
    let Some(mut process) = process_message_create(Some(&PROCESS_MESSAGE_HISTORY_SWIPE.into()))
    else {
        return 1;
    };
    let Some(values) = process.argument_list() else {
        return 1;
    };
    values.set_string(0, Some(&direction.as_str().into()));
    values.set_string(1, Some(&token.as_str().into()));
    frame.send_process_message(
        ProcessId::from(cef_process_id_t::PID_BROWSER),
        Some(&mut process),
    );
    1
}

fn execute_emit(
    state: &RefCell<RenderProcessState>,
    arguments: Option<&[Option<V8Value>]>,
) -> c_int {
    let Some(context) = v8_context_get_current_context() else {
        return 0;
    };
    let Some(frame) = context.frame() else {
        return 0;
    };
    if frame.is_main() == 0 {
        return 1;
    }
    let frame_url = cef_string_into_string(frame.url());
    if !ipc_allowed_browser_with(&frame_url, &state.borrow().embedded_config) {
        return 1;
    }
    if let Some(mut process) = process_message_create(Some(&PROCESS_MESSAGE_JS_EMIT.into()))
        && let Some(arguments_list) = process.argument_list()
        && let Some(arguments) = arguments
        && let Some(Some(arg)) = arguments.first()
        && let Some(arg) = v8_value_to_json(arg)
        && let Ok(arg) = serde_json::to_string(&arg)
    {
        arguments_list.set_string(0, Some(&arg.as_str().into()));
        frame.send_process_message(
            ProcessId::from(cef_process_id_t::PID_BROWSER),
            Some(&mut process),
        );
    }
    1
}

fn execute_bin_emit(
    state: &RefCell<RenderProcessState>,
    arguments: Option<&[Option<V8Value>]>,
) -> c_int {
    let Some(context) = v8_context_get_current_context() else {
        return 0;
    };
    let Some(frame) = context.frame() else {
        return 0;
    };
    let frame_url = cef_string_into_string(frame.url());
    let (allowed, ipc_epoch) = {
        let guard = state.borrow();
        let allowed =
            frame.is_main() != 0 && has_embedded_scheme_with(&frame_url, &guard.embedded_config);
        let epoch = context.browser().and_then(|browser| {
            guard
                .registry
                .browsers
                .get(&browser.identifier())
                .and_then(|state| state.ipc_epoch)
        });
        (allowed, epoch)
    };
    if !allowed {
        return 1;
    }
    let Some(identity) = current_bin_document_token(&context) else {
        return 1;
    };
    let Some(ipc_epoch) = ipc_epoch else {
        return 1;
    };

    if let Some(mut process) = process_message_create(Some(&PROCESS_MESSAGE_BIN_JS_EMIT.into()))
        && let Some(arguments_list) = process.argument_list()
        && let Some(arguments) = arguments
        && let Some(Some(first)) = arguments.first()
    {
        arguments_list.set_string(2, Some(&identity.as_str().into()));
        arguments_list.set_string(3, Some(&ipc_epoch.to_string().as_str().into()));
        let (id, payload_index) = if first.is_string().is_positive() {
            (cef_string_into_string(first.string_value()), 1)
        } else {
            (String::new(), 0)
        };
        if !id.is_empty() {
            arguments_list.set_string(0, Some(&id.as_str().into()));
        }
        let Some(Some(arg)) = arguments.get(payload_index) else {
            return 1;
        };
        if !arg.is_array_buffer().is_positive() {
            return 1;
        }
        let len = arg.array_buffer_byte_length();
        if len == 0 {
            frame.send_process_message(
                ProcessId::from(cef_process_id_t::PID_BROWSER),
                Some(&mut process),
            );
            return 1;
        }
        if len > MAX_BIN_IPC_PAYLOAD_BYTES {
            return 1;
        }
        let data_ptr = arg.array_buffer_data();
        if data_ptr.is_null() {
            return 1;
        }
        let bytes = unsafe { slice::from_raw_parts(data_ptr.cast::<u8>(), len).to_vec() };
        if let Some(mut binary) = binary_value_create(Some(&bytes)) {
            let binary_index = if id.is_empty() { 0 } else { 1 };
            arguments_list.set_binary(binary_index, Some(&mut binary));
            frame.send_process_message(
                ProcessId::from(cef_process_id_t::PID_BROWSER),
                Some(&mut process),
            );
        }
    }
    1
}

fn execute_listen(
    state: &RefCell<RenderProcessState>,
    arguments: Option<&[Option<V8Value>]>,
) -> c_int {
    let Some(context) = v8_context_get_current_context() else {
        return 1;
    };
    let Some(frame) = context.frame() else {
        return 1;
    };
    let frame_url = cef_string_into_string(frame.url());
    if frame.is_main() == 0
        || !has_embedded_scheme_with(&frame_url, &state.borrow().embedded_config)
    {
        return 1;
    }
    if let Some(arguments) = arguments
        && let Some(Some(id)) = arguments.first()
        && id.is_string().is_positive()
        && let Some(Some(callback)) = arguments.get(1)
        && callback.is_function().is_positive()
        && let Some(browser) = context.browser()
        && let Some(token) = current_bin_document_token(&context)
    {
        let _ = ListenerRegistration::from((
            &mut state.borrow_mut().registry,
            browser.identifier(),
            token,
            cef_string_into_string(id.string_value()),
            callback.clone(),
        ));
    }
    1
}
