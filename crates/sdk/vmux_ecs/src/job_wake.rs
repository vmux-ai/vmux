use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use bevy_app::{App, Plugin};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_task::TaskWake;

use crate::channel::ChannelWake;

#[vmux_ecs::phantom_default]
pub struct WakeOnAddPlugin<T: Component>(PhantomData<fn() -> T>);

impl<T: Component> Plugin for WakeOnAddPlugin<T> {
    fn build(&self, app: &mut App) {
        app.add_observer(on_add::<T>);
    }
}

fn on_add<T: Component>(_: On<Add<T>>, wake: Option<Res<JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

#[derive(Resource, Clone)]
#[component(on_insert = sync_wake, on_remove = clear_task_wake)]
pub struct JobWake(pub Waker);

pub struct TaskPoll<'a>(pub Option<&'a JobWake>);

impl TaskPoll<'_> {
    pub fn poll<F: Future + Unpin>(&self, future: &mut F) -> Option<F::Output> {
        let waker = self.0.map_or(Waker::noop(), |wake| &wake.0);
        let mut context = Context::from_waker(waker);
        match Pin::new(future).poll(&mut context) {
            Poll::Ready(output) => Some(output),
            Poll::Pending => None,
        }
    }
}

fn sync_wake(mut world: DeferredWorld, context: HookContext) {
    let Some(wake) = world.get::<JobWake>(context.entity) else {
        return;
    };
    let waker = wake.0.clone();
    world.commands().insert_resource(ChannelWake(waker.clone()));
    world.commands().insert_resource(TaskWake(waker.clone()));
    world.commands().insert_resource(vmux_time::TimeWake(waker));
}

fn clear_task_wake(mut world: DeferredWorld, _context: HookContext) {
    world.commands().remove_resource::<ChannelWake>();
    world.commands().remove_resource::<TaskWake>();
    world.commands().remove_resource::<vmux_time::TimeWake>();
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use std::sync::{Arc, mpsc};

    use bevy_app::App;

    use super::*;

    struct ChannelWakeProbe {
        output: mpsc::SyncSender<()>,
        source: JobWake,
    }

    impl std::task::Wake for ChannelWakeProbe {
        fn wake(self: Arc<Self>) {
            self.source.0.wake_by_ref();
            let _ = self.output.try_send(());
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.source.0.wake_by_ref();
            let _ = self.output.try_send(());
        }
    }

    #[test]
    fn inserting_job_wake_synchronizes_channel_wake() {
        let mut app = App::new();
        let (wake_tx, wake_rx) = mpsc::sync_channel(4);
        app.insert_resource(JobWake(Waker::from(Arc::new(ChannelWakeProbe {
            output: wake_tx,
            source: JobWake(Waker::noop().clone()),
        }))));
        let channel_wake = app.world().resource::<ChannelWake>().clone();
        channel_wake.0.wake_by_ref();
        assert!(wake_rx.try_recv().is_ok());
    }

    #[test]
    fn job_wake_hooks_sync_and_clear_task_wake_resource() {
        let mut app = App::new();
        let (first_tx, first_rx) = mpsc::sync_channel(4);
        app.insert_resource(JobWake(Waker::from(Arc::new(ChannelWakeProbe {
            output: first_tx,
            source: JobWake(Waker::noop().clone()),
        }))));
        app.world().resource::<TaskWake>().0.wake_by_ref();
        assert!(first_rx.try_recv().is_ok());

        let (second_tx, second_rx) = mpsc::sync_channel(4);
        app.insert_resource(JobWake(Waker::from(Arc::new(ChannelWakeProbe {
            output: second_tx,
            source: JobWake(Waker::noop().clone()),
        }))));
        app.world().resource::<TaskWake>().0.wake_by_ref();
        assert!(second_rx.try_recv().is_ok());
        assert!(first_rx.try_recv().is_err());

        app.world_mut().remove_resource::<JobWake>();
        assert!(app.world().get_resource::<TaskWake>().is_none());
    }

    #[test]
    fn job_wake_helpers_forward_wakes_and_handle_absence() {
        let (wake_tx, wake_rx) = mpsc::sync_channel(4);
        let wake = JobWake(Waker::from(Arc::new(ChannelWakeProbe {
            output: wake_tx,
            source: JobWake(Waker::noop().clone()),
        })));

        if let Some(wake) = None::<&JobWake> {
            wake.0.wake_by_ref();
        }
        assert!(wake_rx.try_recv().is_err());

        if let Some(wake) = Some(&wake) {
            wake.0.wake_by_ref();
        }
        assert!(wake_rx.try_recv().is_ok());

        let cloned = wake.0.clone();
        cloned.wake_by_ref();
        assert!(wake_rx.try_recv().is_ok());

        assert!((None).map(|wake: &crate::JobWake| wake.0.clone()).is_none());
        let optional = (Some(&wake))
            .map(|wake: &crate::JobWake| wake.0.clone())
            .expect("waker present");
        optional.wake();
        assert!(wake_rx.try_recv().is_ok());

        let fallback = (None).map_or_else(
            || std::task::Waker::noop().clone(),
            |wake: &crate::JobWake| wake.0.clone(),
        );
        fallback.wake_by_ref();
        assert!(wake_rx.try_recv().is_err());

        let forwarded = (Some(&wake)).map_or_else(
            || std::task::Waker::noop().clone(),
            |wake: &crate::JobWake| wake.0.clone(),
        );
        forwarded.wake();
        assert!(wake_rx.try_recv().is_ok());
    }

    #[test]
    fn task_poll_registers_job_wake_and_handles_missing_wake() {
        struct PendingOnce(bool);

        impl Future for PendingOnce {
            type Output = u32;

            fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<u32> {
                if self.0 {
                    Poll::Ready(42)
                } else {
                    self.0 = true;
                    cx.waker().wake_by_ref();
                    Poll::Pending
                }
            }
        }

        let (wake_tx, wake_rx) = mpsc::sync_channel(4);
        let wake = JobWake(Waker::from(Arc::new(ChannelWakeProbe {
            output: wake_tx,
            source: JobWake(Waker::noop().clone()),
        })));
        let mut future = PendingOnce(false);
        assert_eq!(TaskPoll(Some(&wake)).poll(&mut future), None);
        assert!(wake_rx.try_recv().is_ok());
        assert_eq!(TaskPoll(Some(&wake)).poll(&mut future), Some(42));

        let mut no_wake = PendingOnce(false);
        assert_eq!(TaskPoll(None).poll(&mut no_wake), None);
        assert_eq!(TaskPoll(None).poll(&mut no_wake), Some(42));
    }

    #[test]
    fn wake_on_add_plugin_wakes_job_wake_when_component_is_added() {
        #[derive(Component)]
        struct PendingWork;

        let mut app = App::new();
        let (wake_tx, wake_rx) = mpsc::sync_channel(4);
        app.add_plugins(WakeOnAddPlugin::<PendingWork>::default())
            .insert_resource(JobWake(Waker::from(Arc::new(ChannelWakeProbe {
                output: wake_tx,
                source: JobWake(Waker::noop().clone()),
            }))));

        assert!(wake_rx.try_recv().is_err());
        app.world_mut().spawn(PendingWork);
        assert!(wake_rx.try_recv().is_ok());
    }
}
