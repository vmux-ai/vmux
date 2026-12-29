use std::ops::Deref;

use bevy_ecs::prelude::Resource;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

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
