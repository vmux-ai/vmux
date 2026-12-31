use std::sync::Arc;
use std::task::{Wake, Waker};

use tokio::sync::mpsc;

pub(crate) struct ServiceWake(pub(crate) mpsc::UnboundedSender<()>);

impl From<ServiceWake> for Waker {
    fn from(wake: ServiceWake) -> Self {
        Self::from(Arc::new(wake))
    }
}

impl Wake for ServiceWake {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.send(());
    }
}
