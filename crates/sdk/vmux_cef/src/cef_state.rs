use std::ops::Deref;

use bevy_ecs::prelude::Resource;
use vmux_channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::{
    CefConsoleEvent, CefEvalResultEvent, CefNetworkEvent, MediaPermissionRequest,
    WebviewCefStateEvent,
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
pub struct CefConsoleSender(pub ChannelSender<CefConsoleEvent>);

impl Deref for CefConsoleSender {
    type Target = ChannelSender<CefConsoleEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct CefConsoleReceiver(pub ChannelReceiver<CefConsoleEvent>);

#[derive(Resource, Debug)]
pub struct CefNetworkSender(pub ChannelSender<CefNetworkEvent>);

impl Deref for CefNetworkSender {
    type Target = ChannelSender<CefNetworkEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct CefNetworkReceiver(pub ChannelReceiver<CefNetworkEvent>);

#[derive(Resource, Debug)]
pub struct CefEvalResultSender(pub ChannelSender<CefEvalResultEvent>);

impl Deref for CefEvalResultSender {
    type Target = ChannelSender<CefEvalResultEvent>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct CefEvalResultReceiver(pub ChannelReceiver<CefEvalResultEvent>);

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
