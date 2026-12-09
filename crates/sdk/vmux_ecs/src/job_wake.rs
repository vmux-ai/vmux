use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_task::TaskWake;

use crate::channel::ChannelWake;

#[derive(Resource, Clone)]
#[component(on_insert = sync_wake, on_remove = clear_task_wake)]
pub struct JobWake(pub Waker);

#[derive(Clone, Copy)]
pub struct JobWakeOps<'a>(pub &'a JobWake);

impl JobWakeOps<'_> {
    pub fn wake(self) {
        self.0.0.wake_by_ref();
    }

    pub fn waker(self) -> Waker {
        self.0.0.clone()
    }

    pub fn wake_if(wake: Option<&JobWake>) {
        if let Some(wake) = wake {
            wake.0.wake_by_ref();
        }
    }

    pub fn optional_waker(wake: Option<&JobWake>) -> Option<Waker> {
        wake.map(|wake| JobWakeOps(wake).waker())
    }

    pub fn waker_or_noop(wake: Option<&JobWake>) -> Waker {
        wake.map_or_else(|| Waker::noop().clone(), |wake| JobWakeOps(wake).waker())
    }

    pub fn poll_once<F: Future + Unpin>(self, future: &mut F) -> Poll<F::Output> {
        let mut context = Context::from_waker(&self.0.0);
        Pin::new(future).poll(&mut context)
    }
}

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

        JobWakeOps::wake_if(None);
        assert!(wake_rx.try_recv().is_err());

        JobWakeOps::wake_if(Some(&wake));
        assert!(wake_rx.try_recv().is_ok());

        let cloned = JobWakeOps(&wake).waker();
        cloned.wake_by_ref();
        assert!(wake_rx.try_recv().is_ok());

        assert!(JobWakeOps::optional_waker(None).is_none());
        let optional = JobWakeOps::optional_waker(Some(&wake)).expect("waker present");
        optional.wake();
        assert!(wake_rx.try_recv().is_ok());

        let fallback = JobWakeOps::waker_or_noop(None);
        fallback.wake_by_ref();
        assert!(wake_rx.try_recv().is_err());

        let forwarded = JobWakeOps::waker_or_noop(Some(&wake));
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
}
