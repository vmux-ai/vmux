use std::cell::RefCell;
use std::rc::Rc;

use bevy_ecs::prelude::Entity;
use cef::{Browser, Frame, ImplFrame, ImplListValue, ListValue};
use serde::{Deserialize, Serialize};
use vmux_ecs::channel::ChannelSender;

use super::HandledClientMessage;
use crate::embedded_page::{EmbeddedPageEnvConfig, ipc_allowed_browser_with};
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
    embedded_config: Rc<RefCell<EmbeddedPageEnvConfig>>,
}

impl
    From<(
        Entity,
        ChannelSender<IpcEventRaw>,
        Rc<RefCell<EmbeddedPageEnvConfig>>,
    )> for JsEmitEventHandler
{
    fn from(
        (webview, sender, embedded_config): (
            Entity,
            ChannelSender<IpcEventRaw>,
            Rc<RefCell<EmbeddedPageEnvConfig>>,
        ),
    ) -> Self {
        Self {
            sender,
            webview,
            embedded_config,
        }
    }
}

impl
    From<(
        &JsEmitEventHandler,
        &mut Browser,
        &mut Frame,
        Option<ListValue>,
    )> for HandledClientMessage
{
    fn from(
        (handler, _browser, frame, args): (
            &JsEmitEventHandler,
            &mut Browser,
            &mut Frame,
            Option<ListValue>,
        ),
    ) -> Self {
        if frame.is_main() == 0 {
            return Self;
        }
        let frame_url = cef_string_into_string(frame.url());
        if !ipc_allowed_browser_with(&frame_url, &handler.embedded_config.borrow()) {
            return Self;
        }
        if let Some(args) = args {
            let payload = cef_string_into_string(args.string(0));
            if payload.len() > MAX_JS_IPC_PAYLOAD_BYTES {
                return Self;
            }
            let _ = handler.sender.send(IpcEventRaw {
                webview: handler.webview,
                payload,
            });
        }
        Self
    }
}
