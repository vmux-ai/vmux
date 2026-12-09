use crate::browser_process::client_handler::ProcessMessageHandler;
use crate::core::prelude::{IntoString, PROCESS_MESSAGE_JS_EMIT};
use async_channel::Sender;
use bevy::prelude::Entity;
use cef::{Browser, Frame, ImplFrame, ImplListValue, ListValue};
use serde::{Deserialize, Serialize};

const MAX_JS_IPC_PAYLOAD_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub struct IpcEventRaw {
    pub webview: Entity,
    pub payload: String,
}

pub struct JsEmitEventHandler {
    webview: Entity,
    sender: Sender<IpcEventRaw>,
}

impl JsEmitEventHandler {
    pub const fn new(webview: Entity, sender: Sender<IpcEventRaw>) -> Self {
        Self { sender, webview }
    }
}

impl ProcessMessageHandler for JsEmitEventHandler {
    fn process_name(&self) -> &'static str {
        PROCESS_MESSAGE_JS_EMIT
    }

    fn handle_message(&self, _browser: &mut Browser, frame: &mut Frame, args: Option<ListValue>) {
        if frame.is_main() == 0 {
            return;
        }
        let frame_url = frame.url().into_string();
        if !crate::util::ipc_allowed_browser(&frame_url) {
            return;
        }
        if let Some(args) = args {
            let payload = args.string(0).into_string();
            if payload.len() > MAX_JS_IPC_PAYLOAD_BYTES {
                return;
            }
            let event = IpcEventRaw {
                webview: self.webview,
                payload,
            };
            let _ = self.sender.send_blocking(event);
        }
    }
}
