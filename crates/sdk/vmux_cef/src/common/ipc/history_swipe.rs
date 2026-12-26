use bevy_app::{App, Plugin};
use bevy_ecs::prelude::Resource;
use vmux_channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::HistorySwipeRaw;

#[derive(Resource)]
pub struct HistorySwipeEventSender(pub ChannelSender<HistorySwipeRaw>);

#[derive(Resource)]
pub struct HistorySwipeEventReceiver(pub ChannelReceiver<HistorySwipeRaw>);

pub(super) struct HistorySwipeIpcPlugin;

impl Plugin for HistorySwipeIpcPlugin {
    fn build(&self, app: &mut App) {
        let (sender, receiver) = ChannelSender::bounded(32);
        app.insert_resource(HistorySwipeEventSender(sender))
            .insert_resource(HistorySwipeEventReceiver(receiver.0));
    }
}
