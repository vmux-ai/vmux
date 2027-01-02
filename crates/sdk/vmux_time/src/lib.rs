use std::task::Waker;

use bevy_app::{App, First, Last, Plugin};
use bevy_ecs::message::MessageUpdateSystems;
use bevy_ecs::prelude::*;

pub use calendar::{
    CivilDate, CivilDateTime, CompactMillisStamp, CompactNanosStamp, EpochDays, EpochMillis,
    EpochSecs, FileTimestamp, HourMinute, Local, LocalMidnightMillis, UnixEpoch, Utc,
    UtcDateTimeLabel, WallClock,
};
pub use clock::{Clock, ClockAdvanced, ClockHandle};
pub use deadline::{
    BackoffDelay, BackoffPolicy, Deadline, DeadlinePlugin, DeadlineReached, DeadlineScheduler,
    DeadlineSchedulerHandle, DeadlineSet, Debounce, NextBackoff, RetryBackoff,
};
pub use rate_limit::{
    RateLimitBucketCount, RateLimitCleared, RateLimitDecision, RateLimitIdleEvicted,
    RateLimitPlugin, RateLimitPolicy, RateLimitPolicyApplied, RateLimiter,
};
use scheduler::{DeadlineSchedulerIndex, ScheduleUpdate};
#[cfg(not(target_arch = "wasm32"))]
pub use std::time::Instant;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use std::time::{SystemTime, UNIX_EPOCH};
pub use throttle::{Throttle, ThrottleDecision, ThrottlePolicy, TrailingThrottle};
#[cfg(target_arch = "wasm32")]
pub use web_time::Instant;
#[cfg(target_arch = "wasm32")]
pub(crate) use web_time::{SystemTime, UNIX_EPOCH};

pub mod calendar;
mod clock;
mod deadline;
mod platform;
mod rate_limit;
mod scheduler;
mod throttle;

pub struct TimePlugin;

impl Plugin for TimePlugin {
    fn build(&self, app: &mut App) {
        let scheduler_entity = if let Some(entity) = app
            .world_mut()
            .query_filtered::<Entity, With<DeadlineScheduler>>()
            .iter(app.world())
            .next()
        {
            entity
        } else {
            app.world_mut()
                .spawn((
                    Name::new("Deadline scheduler"),
                    DeadlineScheduler::default(),
                ))
                .id()
        };
        app.init_resource::<Clock>()
            .insert_resource(DeadlineSchedulerIndex(scheduler_entity))
            .configure_sets(
                First,
                (DeadlineSet::Wake, DeadlineSet::Fire)
                    .chain()
                    .after(MessageUpdateSystems),
            )
            .configure_sets(Last, DeadlineSet::Sync)
            .add_observer(bind_wake)
            .add_observer(unbind_wake)
            .add_systems(First, sync_wake.in_set(DeadlineSet::Wake));
    }
}

#[derive(Resource, Clone)]
pub struct TimeWake(pub Waker);

fn bind_wake(
    _trigger: On<Insert<TimeWake>>,
    wake: Option<Res<TimeWake>>,
    clock: Option<Res<Clock>>,
    schedulers: Query<&DeadlineScheduler>,
) {
    let Some(wake) = wake else {
        return;
    };
    let is_fake = clock.as_deref().is_some_and(bool::from);
    if let Ok(scheduler) = schedulers.single() {
        let _ = ScheduleUpdate::from((&scheduler.0, Some(wake.0.clone()), !is_fake));
    }
}

fn unbind_wake(
    _trigger: On<Remove<TimeWake>>,
    clock: Option<Res<Clock>>,
    schedulers: Query<&DeadlineScheduler>,
) {
    let is_fake = clock.as_deref().is_some_and(bool::from);
    if let Ok(scheduler) = schedulers.single() {
        let _ = ScheduleUpdate::from((&scheduler.0, None, !is_fake));
    }
}

fn sync_wake(
    clock: Res<Clock>,
    scheduler: Single<Ref<DeadlineScheduler>>,
    wake: Option<Res<TimeWake>>,
) {
    let handle = &scheduler.0;
    if let Some(wake) = wake {
        if wake.is_changed() || scheduler.is_added() || !bool::from(handle) {
            let _ = ScheduleUpdate::from((handle, Some(wake.0.clone()), !bool::from(&*clock)));
        }
    } else if bool::from(handle) {
        let _ = ScheduleUpdate::from((handle, None, !bool::from(&*clock)));
    }
}
