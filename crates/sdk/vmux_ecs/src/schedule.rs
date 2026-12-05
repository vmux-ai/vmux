use bevy_app::{
    App, First, Last, Plugin, PostStartup, PostUpdate, PreStartup, PreUpdate, Startup, Update,
};
use bevy_ecs::schedule::{ScheduleLabel, SingleThreadedExecutor};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScheduleExecutorPlugin {
    single_threaded: bool,
}

impl Default for ScheduleExecutorPlugin {
    fn default() -> Self {
        Self::single_threaded()
    }
}

impl ScheduleExecutorPlugin {
    pub const fn single_threaded() -> Self {
        Self {
            single_threaded: true,
        }
    }

    pub const fn multi_threaded() -> Self {
        Self {
            single_threaded: false,
        }
    }

    pub const fn is_single_threaded(&self) -> bool {
        self.single_threaded
    }
}

impl Plugin for ScheduleExecutorPlugin {
    fn build(&self, app: &mut App) {
        if !self.single_threaded {
            return;
        }
        for label in [
            PreStartup.intern(),
            Startup.intern(),
            PostStartup.intern(),
            First.intern(),
            PreUpdate.intern(),
            Update.intern(),
            PostUpdate.intern(),
            Last.intern(),
        ] {
            app.edit_schedule(label, |schedule| {
                schedule.set_executor(SingleThreadedExecutor::new());
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread::{self, ThreadId};

    use bevy_ecs::error::{BevyError, ErrorContext};
    use bevy_ecs::prelude::*;
    use bevy_ecs::schedule::{SystemExecutor, SystemSchedule};
    use bevy_ecs::world::World;

    use super::*;

    #[derive(Resource, Default)]
    struct RecordedThreads(Vec<ThreadId>);

    struct CountingExecutor {
        runs: Arc<AtomicUsize>,
        inner: SingleThreadedExecutor,
    }

    impl SystemExecutor for CountingExecutor {
        fn init(&mut self, schedule: &SystemSchedule) {
            self.inner.init(schedule);
        }

        fn run(
            &mut self,
            schedule: &mut SystemSchedule,
            world: &mut World,
            skip_systems: Option<&bevy_ecs::schedule::FixedBitSet>,
            error_handler: fn(BevyError, ErrorContext),
        ) {
            self.runs.fetch_add(1, Ordering::SeqCst);
            self.inner.run(schedule, world, skip_systems, error_handler);
        }

        fn set_apply_final_deferred(&mut self, apply_final_deferred: bool) {
            self.inner.set_apply_final_deferred(apply_final_deferred);
        }
    }

    fn record_thread(mut recorded: ResMut<RecordedThreads>) {
        recorded.0.push(thread::current().id());
    }

    #[test]
    fn default_runs_all_main_schedules_on_calling_thread() {
        let caller = thread::current().id();
        let mut app = App::new();
        app.init_resource::<RecordedThreads>()
            .add_plugins(ScheduleExecutorPlugin::default())
            .add_systems(PreStartup, record_thread)
            .add_systems(Startup, record_thread)
            .add_systems(PostStartup, record_thread)
            .add_systems(First, record_thread)
            .add_systems(PreUpdate, record_thread)
            .add_systems(Update, record_thread)
            .add_systems(PostUpdate, record_thread)
            .add_systems(Last, record_thread);
        app.update();

        let recorded = &app.world().resource::<RecordedThreads>().0;
        assert_eq!(recorded.len(), 8);
        assert!(recorded.iter().all(|id| *id == caller));
    }

    #[test]
    fn multi_threaded_preserves_existing_executor_while_default_replaces_it() {
        let preserved = Arc::new(AtomicUsize::new(0));
        let mut multi = App::new();
        multi.edit_schedule(Update, |schedule| {
            schedule.set_executor(CountingExecutor {
                runs: Arc::clone(&preserved),
                inner: SingleThreadedExecutor::new(),
            });
        });
        multi.add_plugins(ScheduleExecutorPlugin::multi_threaded());
        multi.update();
        assert_eq!(preserved.load(Ordering::SeqCst), 1);

        let replaced = Arc::new(AtomicUsize::new(0));
        let mut single = App::new();
        single.edit_schedule(Update, |schedule| {
            schedule.set_executor(CountingExecutor {
                runs: Arc::clone(&replaced),
                inner: SingleThreadedExecutor::new(),
            });
        });
        single.add_plugins(ScheduleExecutorPlugin::default());
        single.update();
        assert_eq!(replaced.load(Ordering::SeqCst), 0);
    }
}
