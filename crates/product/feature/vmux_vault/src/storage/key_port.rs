use std::task::Waker;

use bevy_ecs::prelude::*;
use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use zeroize::Zeroizing;

use super::keys::KeyStore;

#[derive(Component, Clone)]
pub(crate) struct KeyPort {
    pub(crate) origin: KeyOrigin,
    load: Sender<LoadKeyRequest>,
    observe: Sender<ObserveKeyRequest>,
    pub(crate) wake: Option<Waker>,
}

pub(crate) struct KeyPortIo<'a>(pub(crate) &'a KeyPort);

impl<'a> KeyPortIo<'a> {
    pub(crate) fn open(origin: KeyOrigin, wake: Option<Waker>) -> (KeyPort, KeyIngress) {
        let (load, load_rx) = unbounded();
        let (observe, observe_rx) = unbounded();
        (
            KeyPort {
                origin,
                load,
                observe,
                wake,
            },
            KeyIngress {
                load: load_rx,
                observe: observe_rx,
            },
        )
    }

    fn notify(&self) {
        if let Some(wake) = &self.0.wake {
            wake.wake_by_ref();
        }
    }

    pub(crate) fn observe(&self, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let (reply, response) = bounded(1);
        self.0
            .observe
            .send(ObserveKeyRequest {
                origin: self.0.origin,
                vault_id: vault_id.to_string(),
                reply,
            })
            .map_err(|_| "Vault key operation retired".to_string())?;
        self.notify();
        response
            .recv()
            .map_err(|_| "Vault key operation retired".to_string())?
    }

    pub(crate) fn load(&self, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        let (reply, response) = bounded(1);
        self.0
            .load
            .send(LoadKeyRequest {
                origin: self.0.origin,
                vault_id: vault_id.to_string(),
                reply,
            })
            .map_err(|_| "Vault key operation retired".to_string())?;
        self.notify();
        response
            .recv()
            .map_err(|_| "Vault key operation retired".to_string())?
    }

    pub(crate) fn observation(&self) -> KeyObservation<'a> {
        KeyObservation(self.0)
    }
}

#[derive(Component)]
pub(crate) struct KeyIngress {
    pub(crate) load: Receiver<LoadKeyRequest>,
    pub(crate) observe: Receiver<ObserveKeyRequest>,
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
    pub(crate) reply: Sender<Result<Zeroizing<Vec<u8>>, String>>,
}

pub(crate) struct ObserveKeyRequest {
    pub(crate) origin: KeyOrigin,
    pub(crate) vault_id: String,
    pub(crate) reply: Sender<Result<Zeroizing<Vec<u8>>, String>>,
}

pub(crate) struct KeyObservation<'a>(pub(crate) &'a KeyPort);

impl KeyStore for KeyObservation<'_> {
    fn load(&self, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        KeyPortIo(self.0).observe(vault_id)
    }
}

impl KeyStore for KeyPort {
    fn load(&self, vault_id: &str) -> Result<Zeroizing<Vec<u8>>, String> {
        KeyPortIo(self).load(vault_id)
    }
}
