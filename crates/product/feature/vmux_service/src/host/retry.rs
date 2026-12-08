use std::future::Future;
use std::pin::Pin;
use std::task::Context;

use bevy_ecs::prelude::*;
use bevy_time::{Timer, TimerMode};
use vmux_ecs::JobWake;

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

pub(super) struct RetryBackoff<'a>(pub(super) &'a mut ServiceConnectRetry);

impl RetryBackoff<'_> {
    pub(super) fn failed(&mut self, job_wake: Option<&JobWake>) -> Option<&'static str> {
        self.0.remaining_attempts = self.0.remaining_attempts.saturating_sub(1);
        let message = if self.0.remaining_attempts == 0 && !self.0.reported_unavailable {
            self.0.reported_unavailable = true;
            Some("vmux service unavailable — run `vmux service logs` for details.")
        } else {
            None
        };
        self.0.next_delay_ms = (self.0.next_delay_ms * 2).min(1600);
        let delay = std::time::Duration::from_millis(self.0.next_delay_ms);
        self.0.timer = Timer::new(delay, TimerMode::Once);
        self.0.wake_timer = async_io::Timer::after(delay);
        self.poll_wake(job_wake);
        message
    }

    pub(super) fn rearm(&mut self, job_wake: Option<&JobWake>) {
        let delay = std::time::Duration::from_millis(self.0.next_delay_ms);
        self.0.timer = Timer::new(delay, TimerMode::Once);
        self.0.wake_timer = async_io::Timer::after(delay);
        self.poll_wake(job_wake);
    }

    pub(super) fn poll_wake(&mut self, job_wake: Option<&JobWake>) {
        if let Some(wake) = job_wake {
            let mut context = Context::from_waker(&wake.0);
            if Pin::new(&mut self.0.wake_timer)
                .poll(&mut context)
                .is_ready()
            {
                let remaining = self.0.timer.remaining();
                if !remaining.is_zero() {
                    self.0.wake_timer = async_io::Timer::after(remaining);
                    let _ = Pin::new(&mut self.0.wake_timer).poll(&mut context);
                }
            }
        }
    }
}
