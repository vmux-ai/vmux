use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;
use vmux_transport::DeviceId;

#[derive(Clone)]
pub(crate) struct SessionPublisher {
    started: mpsc::UnboundedSender<SessionStarted>,
    ended: mpsc::UnboundedSender<SessionEnded>,
    registered: Arc<AtomicBool>,
    unentitled: Arc<AtomicBool>,
}

impl SessionPublisher {
    pub(crate) fn channel() -> (
        Self,
        mpsc::UnboundedReceiver<SessionStarted>,
        mpsc::UnboundedReceiver<SessionEnded>,
    ) {
        let (started, started_inbox) = mpsc::unbounded_channel();
        let (ended, ended_inbox) = mpsc::unbounded_channel();
        (
            Self {
                started,
                ended,
                registered: Arc::new(AtomicBool::new(false)),
                unentitled: Arc::new(AtomicBool::new(false)),
            },
            started_inbox,
            ended_inbox,
        )
    }

    pub(crate) fn registered(&self) -> bool {
        self.registered.load(Ordering::Acquire)
    }

    pub(crate) fn unentitled(&self) -> bool {
        self.unentitled.load(Ordering::Acquire)
    }

    pub(crate) fn mark_unentitled(&self) {
        self.unentitled.store(true, Ordering::Release);
    }

    pub(crate) fn clear_unentitled(&self) {
        self.unentitled.store(false, Ordering::Release);
    }

    pub(crate) fn registration(&self) -> RegistrationLease {
        self.unentitled.store(false, Ordering::Release);
        self.registered.store(true, Ordering::Release);
        RegistrationLease(self.registered.clone())
    }

    pub(super) fn open(&self, id: usize, device: DeviceId) -> SessionLease {
        let _ = self.started.send(SessionStarted { id, device });
        SessionLease {
            id,
            ended: self.ended.clone(),
        }
    }
}

pub(crate) struct RegistrationLease(Arc<AtomicBool>);

impl Drop for RegistrationLease {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

pub(crate) struct SessionStarted {
    pub(crate) id: usize,
    pub(crate) device: DeviceId,
}

pub(crate) struct SessionEnded {
    pub(crate) id: usize,
}

pub(super) struct SessionLease {
    id: usize,
    ended: mpsc::UnboundedSender<SessionEnded>,
}

impl Drop for SessionLease {
    fn drop(&mut self) {
        let _ = self.ended.send(SessionEnded { id: self.id });
    }
}
