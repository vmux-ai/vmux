use std::sync::Arc;
use std::task::Waker;

use tokio::sync::mpsc;

pub(crate) struct ServiceWake(mpsc::UnboundedSender<()>);

impl ServiceWake {
    pub(crate) fn waker(wake: mpsc::UnboundedSender<()>) -> Waker {
        Waker::from(Arc::new(Self(wake)))
    }
}

impl std::task::Wake for ServiceWake {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.send(());
    }
}
