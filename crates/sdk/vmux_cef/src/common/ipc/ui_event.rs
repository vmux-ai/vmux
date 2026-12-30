use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Add, Commands, IntoScheduleConfigs, NonSend, On, Remove, ResMut, Resource, SystemSet,
};
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::{
    BinIpcBlocked, BinIpcEpoch, BinIpcEventRaw, Browsers, bin_ipc_context, set_bin_ipc_blocked,
};

#[derive(Resource, Default)]
pub struct BinIpcEventRawChannel(pub Vec<BinIpcEventRaw>);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiEventSystems {
    Drain,
    Flush,
}

fn drain_bin_ipc_events(
    receiver: ResMut<BinIpcEventRawReceiver>,
    mut buffer: ResMut<BinIpcEventRawChannel>,
) {
    buffer.0.clear();
    while let Some(event) = receiver.0.try_recv() {
        buffer.0.push(event);
    }
}

pub(crate) struct BinIpcRawEventPlugin;

impl Plugin for BinIpcRawEventPlugin {
    fn build(&self, app: &mut App) {
        let (tx, rx) = ChannelSender::unbounded();
        app.insert_resource(BinIpcEventRawSender(tx))
            .insert_resource(BinIpcEventRawReceiver(rx.0))
            .init_resource::<BinIpcEventRawChannel>()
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
        set_bin_ipc_blocked(&browsers, &trigger.entity, true);
        if let Some((_, _, epoch)) = bin_ipc_context(&browsers, &trigger.entity) {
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
        set_bin_ipc_blocked(&browsers, &trigger.entity, false);
        if let Some((_, _, epoch)) = bin_ipc_context(&browsers, &trigger.entity) {
            commands
                .entity(trigger.entity)
                .try_insert(BinIpcEpoch(epoch));
        }
    }
}

#[derive(Resource)]
pub struct BinIpcEventRawSender(pub ChannelSender<BinIpcEventRaw>);

#[derive(Resource)]
pub(crate) struct BinIpcEventRawReceiver(pub ChannelReceiver<BinIpcEventRaw>);
