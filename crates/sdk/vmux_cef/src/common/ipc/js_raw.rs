use bevy_ecs::prelude::Resource;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::IpcEventRaw;

#[derive(Resource, Default)]
pub struct IpcEventRawChannel(pub Vec<IpcEventRaw>);

#[derive(Resource)]
pub(crate) struct IpcEventRawSender(pub ChannelSender<IpcEventRaw>);

#[derive(Resource)]
pub(crate) struct IpcEventRawReceiver(pub ChannelReceiver<IpcEventRaw>);
