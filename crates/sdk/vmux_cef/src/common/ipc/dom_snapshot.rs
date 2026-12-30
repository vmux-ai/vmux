use bevy_ecs::message::Message;
use bevy_ecs::prelude::{Entity, Resource};
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::SnapshotResultRaw;

#[derive(Resource)]
pub struct SnapshotResultSender(pub ChannelSender<SnapshotResultRaw>);

#[derive(Resource)]
pub struct SnapshotResultReceiver(pub ChannelReceiver<SnapshotResultRaw>);

#[derive(Message, Clone)]
pub struct SnapshotResult {
    pub webview: Entity,
    pub request_id: String,
    pub json: String,
}
