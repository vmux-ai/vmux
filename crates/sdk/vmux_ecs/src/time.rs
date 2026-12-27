use std::marker::PhantomData;

pub use vmux_time::{
    BackoffPolicy, Clock, ClockHandle, Deadline, DeadlineReached, DeadlineScheduler,
    DeadlineSchedulerHandle, DeadlineSchedulerOps, DeadlineSet, DeadlineSync, Debounce, Instant,
    Pacer, RateLimitDecision, RateLimitPlugin, RateLimitPolicy, RateLimiter, RateLimiters,
    RetryBackoff, Throttle, ThrottleDecision, ThrottlePolicy, TimePlugin, TimeWake,
};

#[vmux_macro::phantom_default]
#[vmux_macro::plugin(requires(TimePlugin, vmux_time::DeadlinePlugin<T>), non_unique)]
pub struct DeadlinePlugin<T: Send + Sync + 'static>(PhantomData<fn() -> T>);
