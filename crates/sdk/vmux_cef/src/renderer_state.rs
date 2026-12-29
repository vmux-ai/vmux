use std::ops::Deref;

use bevy_ecs::prelude::Resource;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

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
