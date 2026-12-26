use std::ops::Deref;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Resource;
use vmux_channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::{WebviewCommittedNavigationEvent, WebviewLoadingStateEvent};

#[derive(Resource, Debug)]
pub struct WebviewLoadingStateSender(pub ChannelSender<WebviewLoadingStateEvent>);

impl Deref for WebviewLoadingStateSender {
    type Target = ChannelSender<WebviewLoadingStateEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct WebviewLoadingStateReceiver(pub ChannelReceiver<WebviewLoadingStateEvent>);

#[derive(Resource, Debug)]
pub struct WebviewCommittedNavigationSender(pub ChannelSender<WebviewCommittedNavigationEvent>);

impl Deref for WebviewCommittedNavigationSender {
    type Target = ChannelSender<WebviewCommittedNavigationEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct WebviewCommittedNavigationReceiver(pub ChannelReceiver<WebviewCommittedNavigationEvent>);

pub(super) struct WebviewLoadingStatePlugin;

impl Plugin for WebviewLoadingStatePlugin {
    fn build(&self, app: &mut App) {
        let (tx, rx) = ChannelSender::unbounded();
        let (nav_tx, nav_rx) = ChannelSender::unbounded();
        app.insert_resource(WebviewLoadingStateSender(tx))
            .insert_resource(WebviewLoadingStateReceiver(rx.0))
            .insert_resource(WebviewCommittedNavigationSender(nav_tx))
            .insert_resource(WebviewCommittedNavigationReceiver(nav_rx.0));
    }
}
