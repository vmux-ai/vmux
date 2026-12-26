use std::cell::RefCell;
use std::rc::Rc;

use bevy_ecs::prelude::Entity;
use cef::{Browser, Frame, ImplFrame, ImplListValue, ListValue};
use serde::{Deserialize, Serialize};
use vmux_channel::ChannelSender;

use crate::embedded_page::{CefEmbeddedPageEnvConfig, ipc_allowed_browser_with};
use crate::v8::cef_string_into_string;

const MAX_JS_IPC_PAYLOAD_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct IpcEventRaw {
    pub webview: Entity,
    pub payload: String,
}

pub struct JsEmitEventHandler {
    webview: Entity,
    sender: ChannelSender<IpcEventRaw>,
    embedded_config: Rc<RefCell<CefEmbeddedPageEnvConfig>>,
}

impl JsEmitEventHandler {
    pub fn new(
        webview: Entity,
        sender: ChannelSender<IpcEventRaw>,
        embedded_config: Rc<RefCell<CefEmbeddedPageEnvConfig>>,
    ) -> Self {
        Self {
            sender,
            webview,
            embedded_config,
        }
    }

    pub(crate) fn handle_message(
        &self,
        _browser: &mut Browser,
        frame: &mut Frame,
        args: Option<ListValue>,
    ) {
        if frame.is_main() == 0 {
            return;
        }
        let frame_url = cef_string_into_string(frame.url());
        if !ipc_allowed_browser_with(&frame_url, &self.embedded_config.borrow()) {
            return;
        }
        if let Some(args) = args {
            let payload = cef_string_into_string(args.string(0));
            if payload.len() > MAX_JS_IPC_PAYLOAD_BYTES {
                return;
            }
            let _ = self.sender.send(IpcEventRaw {
                webview: self.webview,
                payload,
            });
        }
    }
}
