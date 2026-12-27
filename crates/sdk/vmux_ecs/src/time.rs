use std::marker::PhantomData;

pub use vmux_time::calendar;
pub use vmux_time::{
    BackoffPolicy, CivilDate, CivilDateTime, Clock, ClockHandle, CompactMillisStamp,
    CompactNanosStamp, Deadline, DeadlineReached, DeadlineScheduler, DeadlineSchedulerHandle,
    DeadlineSchedulerOps, DeadlineSet, DeadlineSync, Debounce, EpochDays, EpochMillis, EpochSecs,
    FileTimestamp, HourMinute, Instant, Local, LocalMidnightMillis, Pacer, RateLimitDecision,
    RateLimitPlugin, RateLimitPolicy, RateLimiter, RateLimiters, RetryBackoff, Throttle,
    ThrottleDecision, ThrottlePolicy, TimePlugin, TimeWake, UnixEpoch, Utc, UtcDateTimeLabel,
    WallClock,
};

#[vmux_macro::phantom_default]
#[vmux_macro::plugin(requires(TimePlugin, vmux_time::DeadlinePlugin<T>), non_unique)]
pub struct DeadlinePlugin<T: Send + Sync + 'static>(PhantomData<fn() -> T>);
