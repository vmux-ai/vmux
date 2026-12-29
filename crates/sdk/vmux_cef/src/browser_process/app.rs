use std::mem;
use std::ptr;
use std::sync::mpsc::Sender;

use cef::rc::{Rc, RcImpl};
use cef::{
    BrowserProcessHandler, CefString, CommandLine, ImplApp, ImplCommandLine, ImplSchemeRegistrar,
    SchemeRegistrar, WrapApp,
};
use cef_dll_sys::{_cef_app_t, cef_base_ref_counted_t};

use crate::browser_process::browser_process_handler::{
    BrowserProcessHandlerBuilder, EmbeddedConfigSync, WakeProxy, spawn_wake_throttler,
};
use crate::browser_process::{CommandLineConfig, Extensions, MessageLoopTimer, MessageLoopWake};
use crate::embedded_page::cef_scheme_flags;

pub struct BrowserProcessAppBuilder {
    object: *mut RcImpl<_cef_app_t, Self>,
    message_loop_working_requester: Sender<MessageLoopTimer>,
    config: CommandLineConfig,
    extensions: Extensions,
    embedded_scheme: String,
    embedded_config: EmbeddedConfigSync,
    wake_request_tx: Option<Sender<MessageLoopTimer>>,
}

impl
    From<(
        Sender<MessageLoopTimer>,
        CommandLineConfig,
        Extensions,
        String,
        EmbeddedConfigSync,
        Option<WakeProxy>,
        MessageLoopWake,
    )> for BrowserProcessAppBuilder
{
    fn from(
        (
            message_loop_working_requester,
            config,
            extensions,
            embedded_scheme,
            embedded_config,
            wake_proxy,
            wake_policy,
        ): (
            Sender<MessageLoopTimer>,
            CommandLineConfig,
            Extensions,
            String,
            EmbeddedConfigSync,
            Option<WakeProxy>,
            MessageLoopWake,
        ),
    ) -> Self {
        let wake_request_tx = wake_proxy.map(|proxy| spawn_wake_throttler(proxy, wake_policy));
        Self {
            object: ptr::null_mut(),
            message_loop_working_requester,
            config,
            extensions,
            embedded_scheme,
            embedded_config,
            wake_request_tx,
        }
    }
}

impl From<BrowserProcessAppBuilder> for cef::App {
    fn from(builder: BrowserProcessAppBuilder) -> Self {
        Self::new(builder)
    }
}

impl Clone for BrowserProcessAppBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            self.object
        };
        Self {
            object,
            message_loop_working_requester: self.message_loop_working_requester.clone(),
            config: self.config.clone(),
            extensions: self.extensions.clone(),
            embedded_scheme: self.embedded_scheme.clone(),
            embedded_config: self.embedded_config.clone(),
            wake_request_tx: self.wake_request_tx.clone(),
        }
    }
}

impl Rc for BrowserProcessAppBuilder {
    fn as_base(&self) -> &cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl ImplApp for BrowserProcessAppBuilder {
    fn on_before_command_line_processing(
        &self,
        process_type: Option<&CefString>,
        command_line: Option<&mut CommandLine>,
    ) {
        let Some(command_line) = command_line else {
            return;
        };
        for switch in &self.config.switches {
            command_line.append_switch(Some(&(*switch).into()));
        }
        for (name, value) in &self.config.switch_values {
            command_line.append_switch_with_value(Some(&(*name).into()), Some(&(*value).into()));
        }
        let is_browser_process = process_type
            .map(|p| p.to_string())
            .unwrap_or_default()
            .is_empty();
        if is_browser_process {
            for (name, value) in &self.config.browser_process_switch_values {
                command_line.append_switch_with_value(
                    Some(&name.as_str().into()),
                    Some(&value.as_str().into()),
                );
            }
        }
    }

    fn on_register_custom_schemes(&self, registrar: Option<&mut SchemeRegistrar>) {
        if let Some(registrar) = registrar {
            registrar.add_custom_scheme(
                Some(&self.embedded_scheme.as_str().into()),
                cef_scheme_flags() as _,
            );
        }
    }

    fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
        Some(BrowserProcessHandler::from(
            BrowserProcessHandlerBuilder::from((
                self.message_loop_working_requester.clone(),
                self.extensions.clone(),
                self.embedded_config.clone(),
                self.wake_request_tx.clone(),
            )),
        ))
    }

    #[inline]
    fn get_raw(&self) -> *mut _cef_app_t {
        self.object as *mut _cef_app_t
    }
}

impl WrapApp for BrowserProcessAppBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<_cef_app_t, Self>) {
        self.object = object;
    }
}
