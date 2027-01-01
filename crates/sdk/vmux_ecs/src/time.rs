use std::marker::PhantomData;

pub use vmux_time::calendar;
pub use vmux_time::{
    BackoffDelay, BackoffPolicy, CivilDate, CivilDateTime, Clock, ClockAdvanced, ClockHandle,
    CompactMillisStamp,
    CompactNanosStamp, Deadline, DeadlineReached, DeadlineScheduler, DeadlineSchedulerHandle,
    DeadlineSet, Debounce, EpochDays, EpochMillis, EpochSecs, FileTimestamp, HourMinute, Instant,
    Local, LocalMidnightMillis, NextBackoff, RateLimitBucketCount, RateLimitCleared,
    RateLimitDecision, RateLimitIdleEvicted, RateLimitPlugin, RateLimitPolicy,
    RateLimitPolicyApplied, RateLimiter, RetryBackoff, Throttle, ThrottleDecision, ThrottlePolicy,
    TimePlugin, TimeWake, TrailingThrottle, UnixEpoch, Utc, UtcDateTimeLabel, WallClock,
};

#[vmux_macro::phantom_default]
#[vmux_macro::plugin(requires(TimePlugin, vmux_time::DeadlinePlugin<T>), non_unique)]
pub struct DeadlinePlugin<T: Send + Sync + 'static>(PhantomData<fn() -> T>);
