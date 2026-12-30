use std::ops::Deref;

use bevy_ecs::prelude::Resource;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::{
    ConsoleEvent, EvalResultEvent, MediaPermissionRequest, NetworkEvent, WebviewCefStateEvent,
};

#[derive(Resource, Debug)]
pub struct WebviewCefStateSender(pub ChannelSender<WebviewCefStateEvent>);

impl Deref for WebviewCefStateSender {
    type Target = ChannelSender<WebviewCefStateEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct WebviewCefStateReceiver(pub ChannelReceiver<WebviewCefStateEvent>);

#[derive(Resource, Debug)]
pub struct ConsoleSender(pub ChannelSender<ConsoleEvent>);

impl Deref for ConsoleSender {
    type Target = ChannelSender<ConsoleEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct ConsoleReceiver(pub ChannelReceiver<ConsoleEvent>);

#[derive(Resource, Debug)]
pub struct NetworkSender(pub ChannelSender<NetworkEvent>);

impl Deref for NetworkSender {
    type Target = ChannelSender<NetworkEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct NetworkReceiver(pub ChannelReceiver<NetworkEvent>);

#[derive(Resource, Debug)]
pub struct EvalResultSender(pub ChannelSender<EvalResultEvent>);

impl Deref for EvalResultSender {
    type Target = ChannelSender<EvalResultEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct EvalResultReceiver(pub ChannelReceiver<EvalResultEvent>);

#[derive(Resource, Debug)]
pub struct MediaPermissionSender(pub ChannelSender<MediaPermissionRequest>);

impl Deref for MediaPermissionSender {
    type Target = ChannelSender<MediaPermissionRequest>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct MediaPermissionReceiver(pub ChannelReceiver<MediaPermissionRequest>);
