use crate::core::prelude::*;
use async_channel::{Receiver, Sender};
use bevy::prelude::*;

#[derive(Resource, Default)]
pub struct BinIpcEventRawBuffer(pub Vec<BinIpcEventRaw>);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiEventSystems {
    Drain,
    Flush,
}

fn drain_bin_ipc_events(
    receiver: ResMut<BinIpcEventRawReceiver>,
    mut buffer: ResMut<BinIpcEventRawBuffer>,
) {
    buffer.0.clear();
    while let Ok(event) = receiver.0.try_recv() {
        buffer.0.push(event);
    }
}

pub(crate) struct BinIpcRawEventPlugin;

impl Plugin for BinIpcRawEventPlugin {
    fn build(&self, app: &mut App) {
        let (tx, rx) = async_channel::unbounded();
        app.insert_resource(BinIpcEventRawSender(tx))
            .insert_resource(BinIpcEventRawReceiver(rx))
            .init_resource::<BinIpcEventRawBuffer>()
            .configure_sets(Update, UiEventSystems::Drain.before(UiEventSystems::Flush))
            .add_observer(block_bin_ipc)
            .add_observer(unblock_bin_ipc)
            .add_systems(Update, drain_bin_ipc_events.in_set(UiEventSystems::Drain));
    }
}

fn block_bin_ipc(
    trigger: On<Add<BinIpcBlocked>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    if let Some(browsers) = browsers {
        browsers.set_bin_ipc_blocked(&trigger.entity, true);
        if let Some((_, _, epoch)) = browsers.bin_ipc_context(&trigger.entity) {
            commands
                .entity(trigger.entity)
                .try_insert(BinIpcEpoch(epoch));
        }
    }
}

fn unblock_bin_ipc(
    trigger: On<Remove<BinIpcBlocked>>,
    browsers: Option<NonSend<Browsers>>,
    mut commands: Commands,
) {
    if let Some(browsers) = browsers {
        browsers.set_bin_ipc_blocked(&trigger.entity, false);
        if let Some((_, _, epoch)) = browsers.bin_ipc_context(&trigger.entity) {
            commands
                .entity(trigger.entity)
                .try_insert(BinIpcEpoch(epoch));
        }
    }
}

#[derive(Resource)]
pub struct BinIpcEventRawSender(pub Sender<BinIpcEventRaw>);

#[derive(Resource)]
pub(crate) struct BinIpcEventRawReceiver(pub Receiver<BinIpcEventRaw>);
