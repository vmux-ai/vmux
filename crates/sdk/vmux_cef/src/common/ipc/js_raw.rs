use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{ResMut, Resource};
use vmux_channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::IpcEventRaw;

#[derive(Resource, Default)]
pub struct IpcEventRawChannel(pub Vec<IpcEventRaw>);

#[derive(Resource)]
pub(crate) struct IpcEventRawSender(pub ChannelSender<IpcEventRaw>);

#[derive(Resource)]
pub(crate) struct IpcEventRawReceiver(pub ChannelReceiver<IpcEventRaw>);

pub(crate) fn drain_ipc_events(
    receiver: ResMut<IpcEventRawReceiver>,
    mut buffer: ResMut<IpcEventRawChannel>,
) {
    buffer.0.clear();
    while let Some(event) = receiver.0.try_recv() {
        buffer.0.push(event);
    }
}

pub(crate) struct IpcRawEventPlugin;

impl Plugin for IpcRawEventPlugin {
    fn build(&self, app: &mut App) {
        let (tx, rx) = ChannelSender::unbounded();
        app.insert_resource(IpcEventRawSender(tx))
            .insert_resource(IpcEventRawReceiver(rx.0))
            .init_resource::<IpcEventRawChannel>()
            .add_systems(Update, drain_ipc_events);
    }
}
