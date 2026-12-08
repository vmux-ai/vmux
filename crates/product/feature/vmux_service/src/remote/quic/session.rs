use bevy_app::App;
use bevy_ecs::prelude::Bundle;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::mpsc;
use vmux_ecs::channel::ChannelSender;
use vmux_transport::DeviceId;

use crate::driver::ServiceWake;

#[vmux_ecs::channels]
#[derive(Clone)]
struct SessionSenders {
    started: ChannelSender<SessionStarted>,
    ended: ChannelSender<SessionEnded>,
}

#[derive(Clone)]
pub(crate) struct SessionPublisher {
    senders: SessionSenders,
    wake: mpsc::UnboundedSender<()>,
    registered: Arc<AtomicBool>,
    unentitled: Arc<AtomicBool>,
}

impl SessionPublisher {
    pub(crate) fn add_channels(app: &mut App) {
        SessionSenders::add_channels(app);
    }

    pub(crate) fn channel(wake: mpsc::UnboundedSender<()>) -> (Self, impl Bundle) {
        let (senders, receivers) =
            SessionSenders::open_with_waker(ServiceWake::waker(wake.clone()));
        (
            Self {
                senders,
                wake,
                registered: Arc::new(AtomicBool::new(false)),
                unentitled: Arc::new(AtomicBool::new(false)),
            },
            receivers,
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
        let _ = self.wake.send(());
    }

    pub(crate) fn clear_unentitled(&self) {
        self.unentitled.store(false, Ordering::Release);
        self.notify_wake();
    }

    pub(crate) fn notify_wake(&self) {
        let _ = self.wake.send(());
    }

    pub(crate) fn registration(&self) -> RegistrationLease {
        self.unentitled.store(false, Ordering::Release);
        self.registered.store(true, Ordering::Release);
        let _ = self.wake.send(());
        RegistrationLease {
            registered: self.registered.clone(),
            wake: self.wake.clone(),
        }
    }

    pub(super) fn open(&self, id: usize, device: DeviceId) -> SessionLease {
        let _ = self.senders.started.send(SessionStarted { id, device });
        SessionLease {
            id,
            ended: self.senders.ended.clone(),
        }
    }
}

pub(crate) struct RegistrationLease {
    registered: Arc<AtomicBool>,
    wake: mpsc::UnboundedSender<()>,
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

impl Drop for SessionLease {
    fn drop(&mut self) {
        let _ = self.ended.send(SessionEnded { id: self.id });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_unentitled_and_notify_wake_signal_the_wake_channel() {
        let (wake_tx, mut wake_rx) = mpsc::unbounded_channel();
        let (publisher, _channels) = SessionPublisher::channel(wake_tx);
        publisher.clear_unentitled();
        assert!(wake_rx.try_recv().is_ok());
        publisher.notify_wake();
        assert!(wake_rx.try_recv().is_ok());
    }
}
