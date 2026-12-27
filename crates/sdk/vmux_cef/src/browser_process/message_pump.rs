use std::ops::Deref;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::Resource;
use vmux_time::ClockHandle;

const INTERACTION_WAKE_MIN_INTERVAL: Duration = Duration::from_millis(16);
const INTERACTION_WAKE_DURATION: Duration = Duration::from_millis(250);

#[repr(transparent)]
#[derive(Debug)]
pub struct MessageLoopWorkingReceiver(pub Receiver<MessageLoopTimer>);

impl Deref for MessageLoopWorkingReceiver {
    type Target = Receiver<MessageLoopTimer>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Debug, Clone, Copy)]
pub struct MessageLoopTimer(Instant);

impl MessageLoopTimer {
    const MAX_DELAY_MS: i64 = 1000 / 30;
    const MAX_SCHEDULED_DELAY_MS: i64 = 60_000;

    pub fn new(delay_ms: i64) -> Self {
        let now = ClockHandle::default().now();
        let fire_time = if delay_ms <= 0 {
            now
        } else {
            let clamped = delay_ms.min(Self::MAX_SCHEDULED_DELAY_MS) as u64;
            now.checked_add(Duration::from_millis(clamped))
                .unwrap_or(now)
        };
        Self(fire_time)
    }

    #[inline]
    pub fn is_finished(&self) -> bool {
        self.0 <= ClockHandle::default().now()
    }

    #[inline]
    pub fn fire_time(&self) -> Instant {
        self.0
    }

    #[inline]
    pub fn earliest(self, other: Self) -> Self {
        if self.0 <= other.0 { self } else { other }
    }
}

#[derive(Debug)]
pub struct MessageLoopWorkingMaxDelayTimer(MessageLoopTimer);

impl Deref for MessageLoopWorkingMaxDelayTimer {
    type Target = MessageLoopTimer;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Default for MessageLoopWorkingMaxDelayTimer {
    fn default() -> Self {
        Self(MessageLoopTimer::new(MessageLoopTimer::MAX_DELAY_MS))
    }
}

#[derive(Debug)]
struct MessageLoopWakeState {
    started_at: Instant,
    min_interval_nanos: AtomicU64,
    interaction_until_nanos: AtomicU64,
}

#[derive(Resource, Clone, Debug)]
pub struct MessageLoopWake(Arc<MessageLoopWakeState>);

impl Default for MessageLoopWake {
    fn default() -> Self {
        Self(Arc::new(MessageLoopWakeState {
            started_at: ClockHandle::default().now(),
            min_interval_nanos: AtomicU64::new(duration_nanos(
                crate::browser_process::windowless_frame_interval_from_refresh_millihertz(None),
            )),
            interaction_until_nanos: AtomicU64::new(0),
        }))
    }
}

impl MessageLoopWake {
    pub fn set_min_wake_interval(&self, interval: Duration) {
        self.0
            .min_interval_nanos
            .store(duration_nanos(interval), Ordering::Relaxed);
    }

    pub fn begin_interaction(&self) {
        let elapsed = duration_nanos(ClockHandle::default().elapsed_since(self.0.started_at));
        let deadline = elapsed.saturating_add(duration_nanos(INTERACTION_WAKE_DURATION));
        self.0
            .interaction_until_nanos
            .fetch_max(deadline, Ordering::Relaxed);
    }

    pub fn min_wake_interval(&self) -> Duration {
        let configured = Duration::from_nanos(self.0.min_interval_nanos.load(Ordering::Relaxed));
        let elapsed = duration_nanos(ClockHandle::default().elapsed_since(self.0.started_at));
        let interaction_until = self.0.interaction_until_nanos.load(Ordering::Relaxed);
        if elapsed < interaction_until {
            return configured.min(INTERACTION_WAKE_MIN_INTERVAL);
        }
        configured
    }
}

fn duration_nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interaction_boost_lowers_slow_wake_interval_to_sixty_hertz() {
        let policy = MessageLoopWake::default();
        policy.set_min_wake_interval(Duration::from_millis(250));
        assert_eq!(policy.min_wake_interval(), Duration::from_millis(250));

        policy.begin_interaction();
        assert_eq!(policy.min_wake_interval(), INTERACTION_WAKE_MIN_INTERVAL);
    }

    #[test]
    fn interaction_boost_preserves_faster_high_refresh_wake_interval() {
        let policy = MessageLoopWake::default();
        policy.set_min_wake_interval(Duration::from_millis(8));

        policy.begin_interaction();
        assert_eq!(policy.min_wake_interval(), Duration::from_millis(8));
    }
}
