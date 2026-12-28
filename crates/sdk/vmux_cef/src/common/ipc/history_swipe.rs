use bevy_ecs::prelude::Resource;
use vmux_channel::{ChannelReceiver, ChannelSender};

use crate::core::prelude::HistorySwipeRaw;

#[derive(Resource)]
pub struct HistorySwipeEventSender(pub ChannelSender<HistorySwipeRaw>);

#[derive(Resource)]
pub struct HistorySwipeEventReceiver(pub ChannelReceiver<HistorySwipeRaw>);
