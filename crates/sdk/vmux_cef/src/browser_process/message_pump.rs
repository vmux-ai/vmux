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

const MAX_DELAY_MS: i64 = 1000 / 30;
const MAX_SCHEDULED_DELAY_MS: i64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MessageLoopTimer(pub Instant);

impl From<i64> for MessageLoopTimer {
    fn from(delay_ms: i64) -> Self {
        let now = ClockHandle::default().now();
        let fire_time = if delay_ms <= 0 {
            now
        } else {
            let clamped = delay_ms.min(MAX_SCHEDULED_DELAY_MS) as u64;
            now.checked_add(Duration::from_millis(clamped))
                .unwrap_or(now)
        };
        Self(fire_time)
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
        Self(MessageLoopTimer::from(MAX_DELAY_MS))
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

impl From<(&MessageLoopWake, Duration)> for MessageLoopWake {
    fn from((wake, interval): (&MessageLoopWake, Duration)) -> Self {
        wake.0
            .min_interval_nanos
            .store(duration_nanos(interval), Ordering::Relaxed);
        wake.clone()
    }
}

impl From<&MessageLoopWake> for () {
    fn from(wake: &MessageLoopWake) {
        let elapsed = duration_nanos(ClockHandle::default().elapsed_since(wake.0.started_at));
        let deadline = elapsed.saturating_add(duration_nanos(INTERACTION_WAKE_DURATION));
        wake.0
            .interaction_until_nanos
            .fetch_max(deadline, Ordering::Relaxed);
    }
}

impl From<&MessageLoopWake> for Duration {
    fn from(wake: &MessageLoopWake) -> Self {
        let configured = Duration::from_nanos(wake.0.min_interval_nanos.load(Ordering::Relaxed));
        let elapsed = duration_nanos(ClockHandle::default().elapsed_since(wake.0.started_at));
        let interaction_until = wake.0.interaction_until_nanos.load(Ordering::Relaxed);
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
        let _ = MessageLoopWake::from((&policy, Duration::from_millis(250)));
        assert_eq!(Duration::from(&policy), Duration::from_millis(250));

        let () = (&policy).into();
        assert_eq!(Duration::from(&policy), INTERACTION_WAKE_MIN_INTERVAL);
    }

    #[test]
    fn interaction_boost_preserves_faster_high_refresh_wake_interval() {
        let policy = MessageLoopWake::default();
        let _ = MessageLoopWake::from((&policy, Duration::from_millis(8)));

        let () = (&policy).into();
        assert_eq!(Duration::from(&policy), Duration::from_millis(8));
    }
}
