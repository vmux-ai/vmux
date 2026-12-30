use bevy_ecs::prelude::Entity;
use cef::{Browser, Frame, ImplListValue, ListValue};
use vmux_ecs::channel::ChannelSender;

use super::HandledClientMessage;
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

impl From<(Entity, ChannelSender<SnapshotResultRaw>)> for SnapshotResultHandler {
    fn from((webview, sender): (Entity, ChannelSender<SnapshotResultRaw>)) -> Self {
        Self { sender, webview }
    }
}

impl
    From<(
        &SnapshotResultHandler,
        &mut Browser,
        &mut Frame,
        Option<ListValue>,
    )> for HandledClientMessage
{
    fn from(
        (handler, _browser, _frame, args): (
            &SnapshotResultHandler,
            &mut Browser,
            &mut Frame,
            Option<ListValue>,
        ),
    ) -> Self {
        if let Some(args) = args {
            let _ = handler.sender.send(SnapshotResultRaw {
                webview: handler.webview,
                request_id: cef_string_into_string(args.string(0)),
                json: cef_string_into_string(args.string(1)),
            });
        }
        Self
    }
}
