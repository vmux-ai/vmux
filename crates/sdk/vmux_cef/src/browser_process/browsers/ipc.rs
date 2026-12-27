use cef::rc::{Rc, RcImpl};
use cef::sys;
use cef_dll_sys::cef_process_id_t;
use std::mem;
use std::os::raw::c_int;
use std::ptr;

use bevy_ecs::prelude::Entity;
use cef::{
    Browser, DevToolsMessageObserver, ImplBrowser, ImplBrowserHost, ImplDevToolsMessageObserver,
    ImplDictionaryValue, ImplFrame, ImplListValue, ImplProcessMessage, ProcessId,
    WrapDevToolsMessageObserver, binary_value_create, dictionary_value_create,
    process_message_create,
};
use vmux_channel::ChannelSender;

use crate::browser_process::renderer_handler::TextureWake;
use crate::embedded_page::is_trusted_embedded_page_with;
use crate::render_process::render_process_handler::{
    PROCESS_MESSAGE_BIN_HOST_EMIT, PROCESS_MESSAGE_BIN_IPC_EPOCH, PROCESS_MESSAGE_HOST_EMIT,
    PROCESS_MESSAGE_SNAPSHOT,
};
use crate::v8::cef_string_into_string;

use super::Browsers;

#[derive(Clone, Debug)]
pub struct CefEvalResultEvent {
    pub webview: Entity,
    pub message_id: i32,
    pub success: bool,
    pub result_json: String,
}

pub type CefEvalResultSenderInner = ChannelSender<CefEvalResultEvent>;

struct EvalDevToolsObserver {
    object: *mut RcImpl<sys::_cef_dev_tools_message_observer_t, Self>,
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
            object: ptr::null_mut(),
            webview,
            eval_tx,
            wake,
        })
    }
}

impl Rc for EvalDevToolsObserver {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl Clone for EvalDevToolsObserver {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            <Self as Rc>::add_ref(&rc_impl.interface);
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
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_dev_tools_message_observer_t, Self>) {
        self.object = object;
    }
}

impl ImplDevToolsMessageObserver for EvalDevToolsObserver {
    fn on_dev_tools_method_result(
        &self,
        _browser: Option<&mut Browser>,
        message_id: c_int,
        success: c_int,
        result: Option<&[u8]>,
    ) {
        let result_json = result
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default();
        let _ = self.eval_tx.send(CefEvalResultEvent {
            webview: self.webview,
            message_id,
            success: success != 0,
            result_json,
        });
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    fn get_raw(&self) -> *mut sys::_cef_dev_tools_message_observer_t {
        self.object.cast()
    }
}

pub fn bin_ipc_context(browsers: &Browsers, webview: &Entity) -> Option<(u64, u64, u64)> {
    let context = &browsers.browsers.get(webview)?.bin_ipc_context;
    Some((
        context.surface_generation(),
        context.navigation_revision(),
        context.ipc_epoch(),
    ))
}

pub fn loading_identity(browsers: &Browsers, webview: &Entity) -> Option<(u64, u64)> {
    let context = &browsers.browsers.get(webview)?.bin_ipc_context;
    Some((context.surface_generation(), context.navigation_epoch()))
}

pub fn set_bin_ipc_blocked(browsers: &Browsers, webview: &Entity, blocked: bool) {
    if let Some(browser) = browsers.browsers.get(webview) {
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
                ProcessId::from(cef_process_id_t::PID_RENDERER),
                Some(&mut message),
            );
        }
    }
}

pub fn host_emit_ready(browsers: &Browsers, webview: &Entity) -> bool {
    browsers
        .browsers
        .get(webview)
        .is_some_and(|browser| browser.client.main_frame().is_some())
}

pub fn can_emit_to(browsers: &Browsers, webview: &Entity) -> bool {
    browsers.externally_hosted.contains(webview) || host_emit_ready(browsers, webview)
}

pub fn page_url(browsers: &Browsers, webview: &Entity) -> Option<String> {
    let browser = browsers.browsers.get(webview)?;
    let frame = browser.client.main_frame()?;
    Some(cef_string_into_string(frame.url()))
}

pub fn emit_event(
    browsers: &Browsers,
    webview: &Entity,
    id: impl Into<String>,
    event: &serde_json::Value,
) {
    emit_event_raw_json(browsers, webview, id, &event.to_string());
}

pub fn emit_event_raw_json(
    browsers: &Browsers,
    webview: &Entity,
    id: impl Into<String>,
    json_body: &str,
) {
    let embedded_config = browsers.embedded_config.borrow();
    if let Some(mut process_message) =
        process_message_create(Some(&PROCESS_MESSAGE_HOST_EMIT.into()))
        && let Some(argument_list) = process_message.argument_list()
        && let Some(browser) = browsers.browsers.get(webview)
        && let Some(frame) = browser.client.main_frame()
        && let Some((token, ipc_epoch)) = browser.bin_ipc_context.current_authority()
        && is_trusted_embedded_page_with(&cef_string_into_string(frame.url()), &embedded_config)
    {
        argument_list.set_string(0, Some(&id.into().as_str().into()));
        argument_list.set_string(1, Some(&json_body.into()));
        argument_list.set_string(2, Some(&token.as_str().into()));
        argument_list.set_string(3, Some(&ipc_epoch.to_string().as_str().into()));
        frame.send_process_message(
            ProcessId::from(cef_process_id_t::PID_RENDERER),
            Some(&mut process_message),
        );
    }
}

pub fn request_snapshot(browsers: &Browsers, webview: &Entity, request_id: &str) -> bool {
    if let Some(mut process_message) =
        process_message_create(Some(&PROCESS_MESSAGE_SNAPSHOT.into()))
        && let Some(argument_list) = process_message.argument_list()
        && let Some(browser) = browsers.browsers.get(webview)
        && let Some(frame) = browser.client.main_frame()
    {
        argument_list.set_string(0, Some(&request_id.into()));
        frame.send_process_message(
            ProcessId::from(cef_process_id_t::PID_RENDERER),
            Some(&mut process_message),
        );
        true
    } else {
        false
    }
}

pub fn emit_event_bytes(
    browsers: &Browsers,
    webview: &Entity,
    id: impl Into<String>,
    payload: &[u8],
    authority: (u64, u64, u64),
) -> bool {
    let embedded_config = browsers.embedded_config.borrow();
    if let Some(mut process_message) =
        process_message_create(Some(&PROCESS_MESSAGE_BIN_HOST_EMIT.into()))
        && let Some(argument_list) = process_message.argument_list()
        && let Some(browser) = browsers.browsers.get(webview)
        && let Some(frame) = browser.client.main_frame()
        && let Some(token) =
            browser
                .bin_ipc_context
                .authority_token(authority.0, authority.1, authority.2)
        && is_trusted_embedded_page_with(&cef_string_into_string(frame.url()), &embedded_config)
    {
        argument_list.set_string(0, Some(&id.into().as_str().into()));
        if !payload.is_empty()
            && let Some(mut binary) = binary_value_create(Some(payload))
        {
            argument_list.set_binary(1, Some(&mut binary));
        }
        argument_list.set_string(2, Some(&token.as_str().into()));
        argument_list.set_string(3, Some(&authority.2.to_string().as_str().into()));
        frame.send_process_message(
            ProcessId::from(cef_process_id_t::PID_RENDERER),
            Some(&mut process_message),
        );
        return true;
    }
    false
}

pub fn execute_js(browsers: &Browsers, webview: &Entity, script: &str) {
    if let Some(browser) = browsers.browsers.get(webview)
        && let Some(frame) = browser.client.main_frame()
    {
        frame.execute_java_script(Some(&script.into()), None, 0);
    }
}

pub fn evaluate_js_with_result(
    browsers: &Browsers,
    webview: &Entity,
    expression: &str,
) -> Option<i32> {
    let browser = browsers.browsers.get(webview)?;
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
