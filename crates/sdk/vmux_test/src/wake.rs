use std::sync::{Arc, mpsc};
use std::task::{Wake, Waker};

use vmux_ecs::JobWake as EcsJobWake;

pub struct JobWake {
    pub wake: EcsJobWake,
    pub receiver: mpsc::Receiver<()>,
}

impl JobWake {
    pub fn with_capacity(capacity: usize) -> Self {
        let (sender, receiver) = mpsc::sync_channel(capacity.max(1));
        Self {
            wake: EcsJobWake(Waker::from(Arc::new(Notify(sender)))),
            receiver,
        }
    }

    pub fn channel(capacity: usize) -> (EcsJobWake, mpsc::Receiver<()>) {
        let test = Self::with_capacity(capacity);
        (test.wake, test.receiver)
    }
}

struct Notify(mpsc::SyncSender<()>);

impl Wake for Notify {
    fn wake(self: Arc<Self>) {
        let _ = self.0.try_send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn channel_wakes_and_bounds_without_blocking() {
        let (wake, rx) = JobWake::channel(1);
        wake.0.wake_by_ref();
        wake.0.wake_by_ref();
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(rx.try_recv().is_err());
    }
}
