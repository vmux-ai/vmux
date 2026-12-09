use std::sync::{Arc, mpsc};
use std::task::{Wake, Waker};

use vmux_ecs::JobWake;

pub struct TestJobWake;

impl TestJobWake {
    pub fn channel(capacity: usize) -> (JobWake, mpsc::Receiver<()>) {
        let (sender, receiver) = mpsc::sync_channel(capacity.max(1));
        (JobWake(Waker::from(Arc::new(Notify(sender)))), receiver)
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
        let (wake, rx) = TestJobWake::channel(1);
        vmux_ecs::JobWakeOps(&wake).wake();
        vmux_ecs::JobWakeOps(&wake).wake();
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(rx.try_recv().is_err());
    }
}
