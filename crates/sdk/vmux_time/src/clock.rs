use std::ops::{Add, Deref, Sub};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use bevy_ecs::prelude::Resource;

use crate::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Resource, Clone, Default)]
pub struct Clock(pub ClockHandle);

#[derive(Clone, Default)]
pub struct ClockHandle {
    fake: Option<Arc<FakeClock>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockAdvanced;

#[derive(Debug)]
struct FakeClock {
    origin: Instant,
    origin_unix_millis: i64,
    elapsed_nanos: AtomicU64,
}

impl From<i64> for Clock {
    fn from(unix_millis: i64) -> Self {
        Self::from((Instant::now(), unix_millis))
    }
}

impl From<(Instant, i64)> for Clock {
    fn from((monotonic, unix_millis): (Instant, i64)) -> Self {
        Self(ClockHandle {
            fake: Some(Arc::new(FakeClock {
                origin: monotonic,
                origin_unix_millis: unix_millis,
                elapsed_nanos: AtomicU64::new(0),
            })),
        })
    }
}

impl Deref for Clock {
    type Target = ClockHandle;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<&ClockHandle> for bool {
    fn from(handle: &ClockHandle) -> Self {
        handle.fake.is_some()
    }
}

impl From<&Clock> for bool {
    fn from(clock: &Clock) -> Self {
        Self::from(&clock.0)
    }
}

impl From<&ClockHandle> for Instant {
    fn from(handle: &ClockHandle) -> Self {
        match &handle.fake {
            Some(state) => {
                let elapsed = Duration::from_nanos(state.elapsed_nanos.load(Ordering::Acquire));
                state.origin.checked_add(elapsed).unwrap_or(state.origin)
            }
            None => Instant::now(),
        }
    }
}

impl From<&Clock> for Instant {
    fn from(clock: &Clock) -> Self {
        Self::from(&clock.0)
    }
}

impl From<&ClockHandle> for i64 {
    fn from(handle: &ClockHandle) -> Self {
        match &handle.fake {
            Some(state) => {
                let whole_millis = (state.elapsed_nanos.load(Ordering::Acquire) / 1_000_000) as i64;
                state.origin_unix_millis.saturating_add(whole_millis)
            }
            None => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64,
        }
    }
}

impl From<&Clock> for i64 {
    fn from(clock: &Clock) -> Self {
        Self::from(&clock.0)
    }
}

impl Sub<Instant> for &ClockHandle {
    type Output = Duration;

    fn sub(self, earlier: Instant) -> Self::Output {
        Instant::from(self).saturating_duration_since(earlier)
    }
}

impl Sub<Instant> for &Clock {
    type Output = Duration;

    fn sub(self, earlier: Instant) -> Self::Output {
        &self.0 - earlier
    }
}

impl Add<Duration> for &ClockHandle {
    type Output = Instant;

    fn add(self, duration: Duration) -> Self::Output {
        let now = Instant::from(self);
        now.checked_add(duration)
            .or_else(|| now.checked_add(Duration::from_secs(u64::from(u32::MAX))))
            .unwrap_or(now)
    }
}

impl Add<Duration> for &Clock {
    type Output = Instant;

    fn add(self, duration: Duration) -> Self::Output {
        &self.0 + duration
    }
}

impl From<(&ClockHandle, Duration)> for ClockAdvanced {
    fn from((handle, duration): (&ClockHandle, Duration)) -> Self {
        let state = handle
            .fake
            .as_ref()
            .expect("Clock::advance requires a fake clock");
        let delta = u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX);
        let _ = state
            .elapsed_nanos
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                Some(current.saturating_add(delta))
            });
        Self
    }
}

impl From<(&Clock, Duration)> for ClockAdvanced {
    fn from((clock, duration): (&Clock, Duration)) -> Self {
        Self::from((&clock.0, duration))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_clock_advances_monotonic_and_wall_time_deterministically() {
        let origin = Instant::now();
        let clock = Clock::from((origin, 1_700_000_000_000));
        assert!(bool::from(&clock));
        assert_eq!(Instant::from(&clock), origin);
        assert_eq!(i64::from(&clock), 1_700_000_000_000);
        let _ = ClockAdvanced::from((&clock, Duration::from_millis(250)));
        assert_eq!(&clock - origin, Duration::from_millis(250));
        assert_eq!(i64::from(&clock), 1_700_000_000_250);
    }

    #[test]
    fn fake_clock_accumulates_fractional_millisecond_advances() {
        let origin = Instant::now();
        let clock = Clock::from((origin, 1_000));
        let _ = ClockAdvanced::from((&clock, Duration::from_micros(500)));
        assert_eq!(i64::from(&clock), 1_000);
        assert_eq!(&clock - origin, Duration::from_micros(500));
        let _ = ClockAdvanced::from((&clock, Duration::from_micros(500)));
        assert_eq!(i64::from(&clock), 1_001);
        assert_eq!(&clock - origin, Duration::from_millis(1));
        let _ = ClockAdvanced::from((&clock, Duration::from_micros(700)));
        assert_eq!(i64::from(&clock), 1_001);
        let _ = ClockAdvanced::from((&clock, Duration::from_micros(500)));
        assert_eq!(i64::from(&clock), 1_002);
    }

    #[test]
    fn real_clock_reports_non_fake_and_nonzero_unix_millis() {
        let clock = Clock::default();
        assert!(!bool::from(&clock));
        assert!(i64::from(&clock) > 0);
    }
}
