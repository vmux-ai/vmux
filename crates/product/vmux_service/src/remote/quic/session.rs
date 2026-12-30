use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;
use vmux_ecs::channel::ChannelSender;
use vmux_transport::DeviceId;

#[vmux_ecs::channels]
#[derive(Clone)]
pub(crate) struct SessionSenders {
    started: ChannelSender<SessionStarted>,
    ended: ChannelSender<SessionEnded>,
}

#[derive(Clone)]
pub(crate) struct SessionPublisher {
    senders: SessionSenders,
    pub(crate) wake: mpsc::UnboundedSender<()>,
    pub(crate) registered: Arc<AtomicBool>,
    pub(crate) unentitled: Arc<AtomicBool>,
}

impl From<(SessionSenders, mpsc::UnboundedSender<()>)> for SessionPublisher {
    fn from((senders, wake): (SessionSenders, mpsc::UnboundedSender<()>)) -> Self {
        Self {
            senders,
            wake,
            registered: Arc::new(AtomicBool::new(false)),
            unentitled: Arc::new(AtomicBool::new(false)),
        }
    }
}

pub(crate) struct UnentitledMarked;

impl From<&SessionPublisher> for UnentitledMarked {
    fn from(publisher: &SessionPublisher) -> Self {
        publisher.unentitled.store(true, Ordering::Release);
        let _ = publisher.wake.send(());
        Self
    }
}

pub(crate) struct UnentitledCleared;

impl From<&SessionPublisher> for UnentitledCleared {
    fn from(publisher: &SessionPublisher) -> Self {
        publisher.unentitled.store(false, Ordering::Release);
        let _ = publisher.wake.send(());
        Self
    }
}

pub(crate) struct RegistrationLease {
    registered: Arc<AtomicBool>,
    wake: mpsc::UnboundedSender<()>,
}

impl From<&SessionPublisher> for RegistrationLease {
    fn from(publisher: &SessionPublisher) -> Self {
        publisher.unentitled.store(false, Ordering::Release);
        publisher.registered.store(true, Ordering::Release);
        let _ = publisher.wake.send(());
        Self {
            registered: publisher.registered.clone(),
            wake: publisher.wake.clone(),
        }
    }
}

impl Drop for RegistrationLease {
    fn drop(&mut self) {
        self.registered.store(false, Ordering::Release);
        let _ = self.wake.send(());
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
    ended: ChannelSender<SessionEnded>,
}

impl From<(&SessionPublisher, usize, DeviceId)> for SessionLease {
    fn from((publisher, id, device): (&SessionPublisher, usize, DeviceId)) -> Self {
        let _ = publisher
            .senders
            .started
            .send(SessionStarted { id, device });
        Self {
            id,
            ended: publisher.senders.ended.clone(),
        }
    }
}

impl Drop for SessionLease {
    fn drop(&mut self) {
        let _ = self.ended.send(SessionEnded { id: self.id });
    }
}

#[cfg(test)]
mod tests {
    use std::task::Waker;

    use super::*;
    use crate::wake::ServiceWake;

    #[test]
    fn clear_unentitled_and_notify_wake_signal_the_wake_channel() {
        let (wake_tx, mut wake_rx) = mpsc::unbounded_channel();
        let (senders, _channels) =
            SessionSenders::open_with_waker(Waker::from(ServiceWake(wake_tx.clone())));
        let publisher = SessionPublisher::from((senders, wake_tx));
        let _ = UnentitledCleared::from(&publisher);
        assert!(wake_rx.try_recv().is_ok());
        let _ = publisher.wake.send(());
        assert!(wake_rx.try_recv().is_ok());
    }
}
