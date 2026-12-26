use std::cell::RefCell;
use std::collections::BTreeMap;
use std::mem;
use std::os::raw::c_int;
use std::ptr;
use std::rc::Rc as StdRc;

use cef::rc::{Rc, RcImpl};
use cef::{
    Browser, CefString, DictionaryValue, Frame, ImplBinaryValue, ImplBrowser, ImplCommandLine,
    ImplDictionaryValue, ImplFrame, ImplListValue, ImplProcessMessage, ImplRenderProcessHandler,
    ImplV8Context, ImplV8Exception, ImplV8Value, ProcessId, ProcessMessage, V8Context, V8Handler,
    V8Propertyattribute, V8Value, WrapRenderProcessHandler, command_line_get_global, sys,
    v8_value_create_array_buffer_with_copy, v8_value_create_function, v8_value_create_object,
};

use crate::embedded_page::{
    CefEmbeddedPageEnvConfig, EMBEDDED_CONFIG_SWITCH, EXTENSIONS_SWITCH, has_embedded_scheme_with,
};
use crate::render_process::cef_api_handler::CefApiHandler;
use crate::render_process::registry::{
    InitScript, RenderProcessState, bind_bin_document_identity, current_bin_document_token,
    parse_bin_document_token,
};
use crate::v8::accessor::V8DefaultAccessorBuilder;
use crate::v8::interceptor::V8DefaultInterceptorBuilder;
use crate::v8::{cef_string_into_string, json_to_v8};

pub const INIT_SCRIPT_KEY: &str = "init_script";
pub const INIT_SCRIPT_URL_KEY: &str = "init_script_url";
pub const BIN_IPC_SURFACE_GENERATION_KEY: &str = "bin_ipc_surface_generation";
pub const BIN_IPC_EPOCH_KEY: &str = "bin_ipc_epoch";

pub const PROCESS_MESSAGE_HOST_EMIT: &str = "host-emit";
pub const PROCESS_MESSAGE_JS_EMIT: &str = "js-emit";
pub const PROCESS_MESSAGE_HISTORY_SWIPE: &str = "history-swipe";
pub const PROCESS_MESSAGE_BIN_HOST_EMIT: &str = "bin-host-emit";
pub const PROCESS_MESSAGE_BIN_JS_EMIT: &str = "bin-js-emit";
pub const PROCESS_MESSAGE_BIN_DOCUMENT_CONTEXT: &str = "bin-document-context";
pub const PROCESS_MESSAGE_BIN_IPC_EPOCH: &str = "bin-ipc-epoch";
pub const PROCESS_MESSAGE_SNAPSHOT: &str = "vmux-snapshot";
pub const PROCESS_MESSAGE_SNAPSHOT_RESULT: &str = "vmux-snapshot-result";

pub struct RenderProcessHandlerBuilder {
    object: *mut RcImpl<sys::_cef_render_process_handler_t, Self>,
    state: StdRc<RefCell<RenderProcessState>>,
}

impl RenderProcessHandlerBuilder {
    pub fn build() -> RenderProcessHandlerBuilder {
        RenderProcessHandlerBuilder {
            object: ptr::null_mut(),
            state: StdRc::new(RefCell::new(RenderProcessState::default())),
        }
    }
}

impl WrapRenderProcessHandler for RenderProcessHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_render_process_handler_t, Self>) {
        self.object = object;
    }
}

impl Rc for RenderProcessHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for RenderProcessHandlerBuilder {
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

impl ImplRenderProcessHandler for RenderProcessHandlerBuilder {
    fn on_web_kit_initialized(&self) {
        if let Some(config) = load_embedded_config_from_command_line() {
            self.state.borrow_mut().embedded_config = config;
        }
    }

    fn on_browser_created(
        &self,
        browser: Option<&mut Browser>,
        extra: Option<&mut DictionaryValue>,
    ) {
        if let (Some(browser), Some(extra)) = (browser, extra) {
            let id = browser.identifier();
            let surface_generation =
                cef_string_into_string(extra.string(Some(&BIN_IPC_SURFACE_GENERATION_KEY.into())))
                    .parse::<u64>()
                    .ok();
            let ipc_epoch = cef_string_into_string(extra.string(Some(&BIN_IPC_EPOCH_KEY.into())))
                .parse::<u64>()
                .ok();
            let script = cef_string_into_string(extra.string(Some(&INIT_SCRIPT_KEY.into())));
            let init_script = (!script.is_empty()).then(|| InitScript {
                source: script,
                url: cef_string_into_string(extra.string(Some(&INIT_SCRIPT_URL_KEY.into()))),
            });
            self.state.borrow_mut().registry.register_browser(
                id,
                surface_generation,
                ipc_epoch,
                init_script,
            );
        }
    }

    fn on_context_created(
        &self,
        browser: Option<&mut Browser>,
        frame: Option<&mut Frame>,
        context: Option<&mut V8Context>,
    ) {
        if let Some(context) = context
            && let Some(frame) = frame
            && let Some(browser) = browser
        {
            bind_cef_api(&self.state, context);
            eval_extensions_from_command_line(&self.state, context);
            bind_bin_document_identity(&self.state.borrow(), browser, frame, context);
            inject_initialize_scripts(&self.state.borrow(), browser, context, frame);
        }
    }

    fn on_context_released(
        &self,
        browser: Option<&mut Browser>,
        frame: Option<&mut Frame>,
        context: Option<&mut V8Context>,
    ) {
        let Some(browser) = browser else {
            return;
        };
        let Some(frame) = frame else {
            return;
        };
        if frame.is_main() == 0 {
            return;
        }
        let token = context.and_then(|context| {
            if context.enter() == 0 {
                return None;
            }
            let token = current_bin_document_token(context);
            context.exit();
            token
        });
        let mut state = self.state.borrow_mut();
        if let Some(token) = token {
            state.registry.release_context(browser.identifier(), &token);
        } else {
            state.registry.release_active_context(browser.identifier());
        }
    }

    fn on_browser_destroyed(&self, browser: Option<&mut Browser>) {
        if let Some(browser) = browser {
            self.state
                .borrow_mut()
                .registry
                .destroy_browser(browser.identifier());
        }
    }

    fn on_process_message_received(
        &self,
        browser: Option<&mut Browser>,
        frame: Option<&mut Frame>,
        _: ProcessId,
        message: Option<&mut ProcessMessage>,
    ) -> c_int {
        let name = message.as_ref().map(|m| cef_string_into_string(m.name()));
        if name.as_deref() == Some(PROCESS_MESSAGE_SNAPSHOT) {
            if let (Some(message), Some(frame)) = (message, frame) {
                let request_id = message
                    .argument_list()
                    .map(|args| cef_string_into_string(args.string(0)))
                    .unwrap_or_default();
                crate::dom_snapshot::request_dom_snapshot(&*frame, &request_id);
            }
            return 1;
        }
        if name.as_deref() == Some(PROCESS_MESSAGE_BIN_IPC_EPOCH) {
            if let (Some(browser), Some(message)) = (browser, message)
                && let Some(arguments) = message.argument_list()
                && let Ok(epoch) = cef_string_into_string(arguments.string(0)).parse::<u64>()
            {
                self.state
                    .borrow_mut()
                    .registry
                    .set_ipc_epoch(browser.identifier(), epoch);
            }
            return 1;
        }
        if let Some(browser) = browser
            && let Some(message) = message
            && let Some(frame) = frame
        {
            let frame_url = cef_string_into_string(frame.url());
            if has_embedded_scheme_with(&frame_url, &self.state.borrow().embedded_config) {
                let browser_id = browser.identifier();
                match cef_string_into_string(message.name()).as_str() {
                    PROCESS_MESSAGE_HOST_EMIT => {
                        if let Some(ctx) = frame.v8_context() {
                            handle_listen_message(&self.state, message, browser_id, ctx);
                        }
                    }
                    PROCESS_MESSAGE_BIN_HOST_EMIT => {
                        if let Some(ctx) = frame.v8_context() {
                            handle_bin_listen_message(&self.state, message, browser_id, ctx);
                        }
                    }
                    _ => {}
                }
            }
        }
        1
    }

    #[inline]
    fn get_raw(&self) -> *mut sys::_cef_render_process_handler_t {
        self.object.cast()
    }
}

fn load_embedded_config_from_command_line() -> Option<CefEmbeddedPageEnvConfig> {
    let cmd_line = command_line_get_global()?;
    if cmd_line.has_switch(Some(&EMBEDDED_CONFIG_SWITCH.into())) == 0 {
        return None;
    }
    let json = cef_string_into_string(cmd_line.switch_value(Some(&EMBEDDED_CONFIG_SWITCH.into())));
    if json.is_empty() {
        return None;
    }
    serde_json::from_str::<CefEmbeddedPageEnvConfig>(&json).ok()
}

fn inject_initialize_scripts(
    state: &RenderProcessState,
    browser: &mut Browser,
    context: &mut V8Context,
    frame: &mut Frame,
) {
    let id = browser.identifier();
    let frame_url = cef_string_into_string(frame.url());
    let script = state
        .registry
        .init_script_for(id, &frame_url, frame.is_main() != 0)
        .map(|source| CefString::from(source.as_str()));
    if let Some(script) = script {
        context.enter();
        let mut retval: Option<V8Value> = None;
        let mut exception: Option<cef::V8Exception> = None;
        let result = context.eval(
            Some(&script),
            Some(&(&frame.url()).into()),
            0,
            Some(&mut retval),
            Some(&mut exception),
        );
        if result == 0 {
            if let Some(ex) = exception {
                eprintln!(
                    "vmux_cef: eval failed - message: {}, line: {}, column: {}",
                    cef_string_into_string(ex.message()),
                    ex.line_number(),
                    ex.start_column(),
                );
            } else {
                eprintln!("vmux_cef: eval failed with no exception details");
            }
        }
        context.exit();
    }
}

fn handle_listen_message(
    state: &RefCell<RenderProcessState>,
    message: &ProcessMessage,
    browser_id: c_int,
    mut ctx: V8Context,
) {
    let Some(argument_list) = message.argument_list() else {
        return;
    };
    let Some((token, epoch)) = parse_host_message_auth(&argument_list) else {
        return;
    };
    let id = cef_string_into_string(argument_list.string(0));
    let payload = cef_string_into_string(argument_list.string(1));
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&payload) else {
        return;
    };
    let callbacks = {
        let guard = state.borrow();
        if guard.registry.ipc_epoch(browser_id) != Some(epoch) {
            return;
        }
        guard.registry.listeners(browser_id, &token, &id)
    };
    let Some(callbacks) = callbacks else {
        return;
    };
    if ctx.enter().is_positive() {
        if current_bin_document_token(&ctx).as_deref() == Some(token.as_str()) {
            for callback in callbacks {
                let mut obj = v8_value_create_object(
                    Some(&mut V8DefaultAccessorBuilder::build()),
                    Some(&mut V8DefaultInterceptorBuilder::build()),
                );
                if let Some(arg) = json_to_v8(value.clone()) {
                    let _ = callback.execute_function_with_context(
                        Some(&mut ctx),
                        obj.as_mut(),
                        Some(&[Some(arg)]),
                    );
                }
            }
        }
        ctx.exit();
    }
}

fn handle_bin_listen_message(
    state: &RefCell<RenderProcessState>,
    message: &ProcessMessage,
    browser_id: c_int,
    mut ctx: V8Context,
) {
    let Some(argument_list) = message.argument_list() else {
        return;
    };
    let Some((token, epoch)) = parse_host_message_auth(&argument_list) else {
        return;
    };
    let id = cef_string_into_string(argument_list.string(0));
    let mut buffer = match argument_list.binary(1) {
        Some(binary) => {
            let len = binary.size();
            let mut buf = vec![0u8; len];
            binary.data(Some(&mut buf), 0);
            buf
        }
        None => Vec::new(),
    };
    let len = buffer.len();
    let callbacks = {
        let guard = state.borrow();
        if guard.registry.ipc_epoch(browser_id) != Some(epoch) {
            return;
        }
        guard.registry.listeners(browser_id, &token, &id)
    };
    let Some(callbacks) = callbacks else {
        return;
    };
    if ctx.enter().is_positive() {
        if current_bin_document_token(&ctx).as_deref() == Some(token.as_str()) {
            for callback in callbacks {
                let array_buffer = v8_value_create_array_buffer_with_copy(buffer.as_mut_ptr(), len);
                let mut this = v8_value_create_object(
                    Some(&mut V8DefaultAccessorBuilder::build()),
                    Some(&mut V8DefaultInterceptorBuilder::build()),
                );
                let _ = callback.execute_function_with_context(
                    Some(&mut ctx),
                    this.as_mut(),
                    Some(&[array_buffer]),
                );
            }
        }
        ctx.exit();
    }
}

fn parse_host_message_auth(arguments: &cef::ListValue) -> Option<(String, u64)> {
    let token = cef_string_into_string(arguments.string(2));
    parse_bin_document_token(&token)?;
    let epoch = cef_string_into_string(arguments.string(3))
        .parse::<u64>()
        .ok()?;
    Some((token, epoch))
}

fn bind_cef_api(state: &StdRc<RefCell<RenderProcessState>>, context: &V8Context) {
    let Some(global) = context.global() else {
        return;
    };
    let Some(mut cef) = v8_value_create_object(None, None) else {
        return;
    };
    let mut handler = V8Handler::new(CefApiHandler::new(StdRc::clone(state)));
    for (js_name, native_name) in [
        ("emit", "__cef_emit"),
        ("listen", "__cef_listen"),
        ("binEmit", "__cef_bin_emit"),
        ("binListen", "__cef_listen"),
        ("historySwipe", "__cef_history_swipe"),
    ] {
        let Some(mut function) =
            v8_value_create_function(Some(&CefString::from(native_name)), Some(&mut handler))
        else {
            return;
        };
        if cef.set_value_bykey(
            Some(&CefString::from(js_name)),
            Some(&mut function),
            V8Propertyattribute::default(),
        ) == 0
        {
            return;
        }
    }
    let _ = global.set_value_bykey(
        Some(&CefString::from("cef")),
        Some(&mut cef),
        V8Propertyattribute::default(),
    );
}

fn eval_extensions_from_command_line(state: &RefCell<RenderProcessState>, context: &V8Context) {
    let extensions = {
        let mut guard = state.borrow_mut();
        if guard.extensions.is_none() {
            let loaded = load_extensions_from_command_line();
            guard.extensions = Some(loaded);
        }
        guard.extensions.clone().unwrap_or_default()
    };
    for (name, code) in extensions.iter().filter(|(_, code)| !code.is_empty()) {
        let url = format!("cef://localhost/__extensions__/{name}.js");
        let mut retval: Option<V8Value> = None;
        let mut exception: Option<cef::V8Exception> = None;
        let _ = context.eval(
            Some(&CefString::from(code.as_str())),
            Some(&CefString::from(url.as_str())),
            0,
            Some(&mut retval),
            Some(&mut exception),
        );
    }
}

fn load_extensions_from_command_line() -> Vec<(String, String)> {
    let Some(cmd_line) = command_line_get_global() else {
        return Vec::new();
    };
    if cmd_line.has_switch(Some(&EXTENSIONS_SWITCH.into())) == 0 {
        return Vec::new();
    }
    let json = cef_string_into_string(cmd_line.switch_value(Some(&EXTENSIONS_SWITCH.into())));
    if json.is_empty() {
        return Vec::new();
    }
    serde_json::from_str::<BTreeMap<String, String>>(&json)
        .unwrap_or_default()
        .into_iter()
        .collect()
}
