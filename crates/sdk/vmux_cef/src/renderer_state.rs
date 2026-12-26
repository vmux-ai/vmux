use std::ops::Deref;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Resource;
use vmux_channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::WebviewRendererTerminatedEvent;

#[derive(Resource, Debug)]
pub struct WebviewRendererTerminatedSender(pub ChannelSender<WebviewRendererTerminatedEvent>);

impl Deref for WebviewRendererTerminatedSender {
    type Target = ChannelSender<WebviewRendererTerminatedEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct WebviewRendererTerminatedReceiver(pub ChannelReceiver<WebviewRendererTerminatedEvent>);

pub(super) struct WebviewRendererStatePlugin;

impl Plugin for WebviewRendererStatePlugin {
    fn build(&self, app: &mut App) {
        let (tx, rx) = ChannelSender::unbounded();
        app.insert_resource(WebviewRendererTerminatedSender(tx))
            .insert_resource(WebviewRendererTerminatedReceiver(rx.0));
    }
}
