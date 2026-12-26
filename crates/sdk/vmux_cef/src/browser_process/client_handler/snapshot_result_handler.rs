use bevy_ecs::prelude::Entity;
use cef::{Browser, Frame, ImplListValue, ListValue};
use vmux_channel::ChannelSender;

use crate::v8::cef_string_into_string;

#[derive(Debug, Clone)]
pub struct SnapshotResultRaw {
    pub webview: Entity,
    pub request_id: String,
    pub json: String,
}

pub struct SnapshotResultHandler {
    webview: Entity,
    sender: ChannelSender<SnapshotResultRaw>,
}

impl SnapshotResultHandler {
    pub fn new(webview: Entity, sender: ChannelSender<SnapshotResultRaw>) -> Self {
        Self { sender, webview }
    }

    pub(crate) fn handle_message(
        &self,
        _browser: &mut Browser,
        _frame: &mut Frame,
        args: Option<ListValue>,
    ) {
        if let Some(args) = args {
            let _ = self.sender.send(SnapshotResultRaw {
                webview: self.webview,
                request_id: cef_string_into_string(args.string(0)),
                json: cef_string_into_string(args.string(1)),
            });
        }
    }
}
