use std::task::Waker;

use bevy_app::{App, First, Last};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;

pub use clock::{Clock, ClockOps};
pub use deadline::{
    BackoffPolicy, Deadline, DeadlineMut, DeadlineOps, DeadlinePlugin, DeadlineReached,
    DeadlineScheduler, DeadlineSchedulerOps, DeadlineSet, DeadlineSync, Debounce, DebounceMut,
    DebounceOps, RetryBackoff, RetryBackoffMut, RetryBackoffOps,
};
pub use rate_limit::{
    RateLimitDecision, RateLimitPlugin, RateLimitPolicy, RateLimiter, RateLimiterMut,
    RateLimiterOps,
};

mod clock;
mod deadline;
mod driver;
mod rate_limit;

#[vmux_macro::plugin(resources(Clock, DeadlineScheduler), configure)]
pub struct TimePlugin;

impl TimePlugin {
    fn configure(&self, app: &mut App) {
        app.configure_sets(First, (DeadlineSet::Wake, DeadlineSet::Fire).chain())
            .configure_sets(Last, DeadlineSet::Sync)
            .add_systems(First, sync_wake.in_set(DeadlineSet::Wake));
    }
}

#[derive(Resource, Clone)]
#[component(on_insert = bind_wake, on_remove = unbind_wake)]
pub struct TimeWake(pub Waker);

fn bind_wake(world: DeferredWorld, context: HookContext) {
    let Some(wake) = world.get::<TimeWake>(context.entity) else {
        return;
    };
    let waker = wake.0.clone();
    let is_fake = world
        .get_resource::<Clock>()
        .is_some_and(|clock| ClockOps(clock).is_fake());
    if let Some(scheduler) = world.get_resource::<DeadlineScheduler>() {
        DeadlineSchedulerOps(scheduler).set_waker(Some(waker), !is_fake);
    }
}

fn unbind_wake(world: DeferredWorld, _context: HookContext) {
    let is_fake = world
        .get_resource::<Clock>()
        .is_some_and(|clock| ClockOps(clock).is_fake());
    if let Some(scheduler) = world.get_resource::<DeadlineScheduler>() {
        DeadlineSchedulerOps(scheduler).set_waker(None, !is_fake);
    }
}

fn sync_wake(clock: Res<Clock>, scheduler: Res<DeadlineScheduler>, wake: Option<Res<TimeWake>>) {
    let ops = DeadlineSchedulerOps(&scheduler);
    if let Some(wake) = wake {
        if wake.is_changed() || scheduler.is_added() || !ops.has_waker() {
            ops.set_waker(Some(wake.0.clone()), !ClockOps(&clock).is_fake());
        }
    } else if ops.has_waker() {
        ops.set_waker(None, !ClockOps(&clock).is_fake());
    }
}
