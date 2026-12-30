use std::ops::Deref;

use bevy_ecs::prelude::Resource;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::WebviewPopupEvent;

#[derive(Resource, Debug)]
pub struct WebviewPopupSender(pub ChannelSender<WebviewPopupEvent>);

impl Deref for WebviewPopupSender {
    type Target = ChannelSender<WebviewPopupEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct WebviewPopupReceiver(pub ChannelReceiver<WebviewPopupEvent>);
