use std::task::Waker;

use bevy_ecs::prelude::*;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};
use zeroize::Zeroizing;

#[derive(Component, Clone)]
pub(crate) struct KeyPort {
    pub(crate) origin: KeyOrigin,
    pub(crate) load: ChannelSender<LoadKeyRequest>,
    pub(crate) observe: ChannelSender<ObserveKeyRequest>,
    pub(crate) wake: Option<Waker>,
}

pub(crate) struct KeyPortIo<'a>(pub(crate) &'a KeyPort);

impl<'a> KeyPortIo<'a> {
    pub(crate) fn open(origin: KeyOrigin, wake: Option<Waker>) -> (KeyPort, KeyIngress) {
        let (load, load_rx) = ChannelSender::unbounded();
        let (observe, observe_rx) = ChannelSender::unbounded();
        if let Some(waker) = &wake {
            load.bind_waker(waker.clone());
            observe.bind_waker(waker.clone());
        }
        (
            KeyPort {
                origin,
                load,
                observe,
                wake,
            },
            KeyIngress {
                load: load_rx.0,
                observe: observe_rx.0,
            },
        )
    }

    pub(crate) fn observation(&self) -> KeyObservation<'a> {
        KeyObservation(self.0)
    }
}

#[derive(Component)]
pub(crate) struct KeyIngress {
    pub(crate) load: ChannelReceiver<LoadKeyRequest>,
    pub(crate) observe: ChannelReceiver<ObserveKeyRequest>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyOrigin {
    pub(crate) operation: Entity,
    pub(crate) namespace: Entity,
    pub(crate) generation: u64,
    pub(crate) admission: u64,
}

pub(crate) struct LoadKeyRequest {
    pub(crate) origin: KeyOrigin,
    pub(crate) vault_id: String,
    pub(crate) reply: ChannelSender<Result<Zeroizing<Vec<u8>>, String>>,
}

pub(crate) struct ObserveKeyRequest {
    pub(crate) origin: KeyOrigin,
    pub(crate) vault_id: String,
    pub(crate) reply: ChannelSender<Result<Zeroizing<Vec<u8>>, String>>,
}

pub(crate) struct KeyObservation<'a>(pub(crate) &'a KeyPort);
