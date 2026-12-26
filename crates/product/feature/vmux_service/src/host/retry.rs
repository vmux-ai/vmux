use bevy_ecs::prelude::*;
use bevy_time::{Timer, TimerMode};

#[derive(Component)]
pub(super) struct ServiceConnectRetry {
    pub(super) timer: Timer,
    pub(super) wake_timer: async_io::Timer,
    pub(super) next_delay_ms: u64,
    pub(super) remaining_attempts: u32,
    pub(super) reported_unavailable: bool,
}

impl Default for ServiceConnectRetry {
    fn default() -> Self {
        Self {
            timer: Timer::from_seconds(0.05, TimerMode::Once),
            wake_timer: async_io::Timer::after(std::time::Duration::from_millis(50)),
            next_delay_ms: 50,
            remaining_attempts: 6,
            reported_unavailable: false,
        }
    }
}
