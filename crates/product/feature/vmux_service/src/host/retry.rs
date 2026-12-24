use bevy_ecs::prelude::*;
use bevy_time::{Timer, TimerMode};
use vmux_ecs::JobWake;
use vmux_ecs::service::ServiceUnavailable;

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

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct ServiceRetry<'w, 's> {
    job_wake: Option<Res<'w, JobWake>>,
    pub(super) commands: Commands<'w, 's>,
}

impl ServiceRetry<'_, '_> {
    pub(super) fn fail(&mut self, entity: Entity, retry: &mut ServiceConnectRetry) {
        retry.remaining_attempts = retry.remaining_attempts.saturating_sub(1);
        let message = if retry.remaining_attempts == 0 && !retry.reported_unavailable {
            retry.reported_unavailable = true;
            Some("vmux service unavailable — run `vmux service logs` for details.")
        } else {
            None
        };
        retry.next_delay_ms = (retry.next_delay_ms * 2).min(1600);
        let delay = std::time::Duration::from_millis(retry.next_delay_ms);
        retry.timer = Timer::new(delay, TimerMode::Once);
        retry.wake_timer = async_io::Timer::after(delay);
        self.poll(retry);
        if let Some(message) = message {
            tracing::error!(message);
            self.commands
                .entity(entity)
                .insert(ServiceUnavailable(message.to_string()));
        }
    }

    pub(super) fn poll(&self, retry: &mut ServiceConnectRetry) {
        if let Some(wake) = self.job_wake.as_deref()
            && std::pin::Pin::new(&mut retry.wake_timer)
                .poll(&mut std::task::Context::from_waker(&wake.0))
                .is_ready()
        {
            let remaining = retry.timer.remaining();
            if !remaining.is_zero() {
                retry.wake_timer = async_io::Timer::after(remaining);
                let _ = std::pin::Pin::new(&mut retry.wake_timer)
                    .poll(&mut std::task::Context::from_waker(&wake.0));
            }
        }
    }
}
