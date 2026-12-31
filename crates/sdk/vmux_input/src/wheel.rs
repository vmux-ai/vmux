use bevy_ecs::prelude::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use vmux_ecs::channel::{AsyncChannel, ChannelSender};
pub use vmux_ecs::input::{NativeWheelInput, WheelPhase};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WheelInputSet;

#[derive(Clone)]
pub struct WheelQueue {
    pub(super) sender: ChannelSender<NativeWheelInput>,
    pub(super) receiver: Arc<AsyncChannel<NativeWheelInput>>,
    pub(super) lost: Arc<AtomicBool>,
}

impl Default for WheelQueue {
    fn default() -> Self {
        let (sender, receiver) = ChannelSender::bounded(256);
        Self {
            sender,
            receiver: Arc::new(receiver),
            lost: Arc::new(AtomicBool::new(false)),
        }
    }
}

pub struct WheelQueued;

impl From<(&WheelQueue, NativeWheelInput)> for WheelQueued {
    fn from((queue, input): (&WheelQueue, NativeWheelInput)) -> Self {
        if queue.sender.send(input).is_err() {
            queue.lost.store(true, Ordering::SeqCst);
            let _ = queue.receiver.drain();
        }
        Self
    }
}

#[derive(Component, Clone, Default)]
pub struct WheelInbox {
    pub queue: WheelQueue,
}
