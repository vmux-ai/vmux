use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::{Message, MessageWriter};
use bevy_ecs::prelude::{Entity, Res, Resource};
use vmux_channel::{ChannelReceiver, ChannelSender};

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

fn drain_snapshot_results(
    receiver: Res<SnapshotResultReceiver>,
    mut writer: MessageWriter<SnapshotResult>,
) {
    while let Some(raw) = receiver.0.try_recv() {
        writer.write(SnapshotResult {
            webview: raw.webview,
            request_id: raw.request_id,
            json: raw.json,
        });
    }
}

pub(crate) struct DomSnapshotPlugin;

impl Plugin for DomSnapshotPlugin {
    fn build(&self, app: &mut App) {
        let (tx, rx) = ChannelSender::unbounded();
        app.insert_resource(SnapshotResultSender(tx))
            .insert_resource(SnapshotResultReceiver(rx.0))
            .add_message::<SnapshotResult>()
            .add_systems(Update, drain_snapshot_results);
    }
}
