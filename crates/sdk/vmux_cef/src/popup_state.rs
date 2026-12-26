use std::ops::Deref;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Resource;
use vmux_channel::{ChannelReceiver, ChannelSender};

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

pub(super) struct WebviewPopupPlugin;

impl Plugin for WebviewPopupPlugin {
    fn build(&self, app: &mut App) {
        let (tx, rx) = ChannelSender::unbounded();
        app.insert_resource(WebviewPopupSender(tx))
            .insert_resource(WebviewPopupReceiver(rx.0));
    }
}
