use bevy_ecs::prelude::*;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
pub use vmux_ecs::input::{NativeWheelInput, WheelPhase};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WheelInputSet;

#[derive(Clone, Default)]
pub struct WheelQueue {
    pub(super) pending: Arc<Mutex<VecDeque<NativeWheelInput>>>,
    pub(super) lost: Arc<AtomicBool>,
}

impl WheelQueue {
    pub fn record(&self, input: NativeWheelInput) {
        let Ok(mut pending) = self.pending.try_lock() else {
            self.lost.store(true, Ordering::SeqCst);
            return;
        };
        if pending.len() == 256 {
            pending.clear();
            self.lost.store(true, Ordering::SeqCst);
            return;
        }
        pending.push_back(input);
    }
}

#[derive(Component, Clone, Default)]
pub struct WheelInbox {
    pub queue: WheelQueue,
}
