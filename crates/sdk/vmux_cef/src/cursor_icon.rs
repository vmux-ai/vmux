use std::ops::Deref;

use bevy_ecs::prelude::Resource;
use bevy_window::SystemCursorIcon;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

#[derive(Resource, Debug)]
pub(crate) struct SystemCursorIconSender(pub(crate) ChannelSender<SystemCursorIcon>);

impl Deref for SystemCursorIconSender {
    type Target = ChannelSender<SystemCursorIcon>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub(crate) struct SystemCursorIconReceiver(pub(crate) ChannelReceiver<SystemCursorIcon>);
