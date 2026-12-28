use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::task::{Context, Poll, Waker};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::channel::ChannelSender;
use zeroize::Zeroizing;

use crate::storage::VaultStorage;
pub(crate) use crate::storage::keys::port::KeyPort;
pub(super) use crate::storage::keys::port::{KeyOrigin, KeyPortIo};
use crate::storage::keys::{LOCKED, NativeKeyAccess};
use call::NativeCall;

mod admit;
mod call;
mod execute;
mod retire;
mod submit;
#[cfg(test)]
mod tests;

pub(super) struct KeyAuthorityPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct KeyAuthoritySet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum KeyPhase {
    Retire,
    Admit,
    Submit,
    Execute,
}

impl Plugin for KeyAuthorityPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<LockVault>()
            .configure_sets(
                Update,
                (
                    KeyPhase::Retire,
                    KeyPhase::Admit,
                    KeyPhase::Submit,
                    KeyPhase::Execute,
                )
                    .chain()
                    .in_set(KeyAuthoritySet)
                    .after(super::RuntimeSet)
                    .before(super::OperationSet),
            )
            .add_plugins((
                retire::RetirePlugin,
                admit::AdmitPlugin,
                submit::SubmitPlugin,
                execute::ExecutePlugin,
            ));
    }
}

pub(crate) struct NativeCallPoll<'a, T: Send + 'static>(pub(crate) &'a mut NativeCall<T>);

impl<T: Send + 'static> NativeCallPoll<'_, T> {
    pub(crate) fn poll(&mut self) -> Option<Result<T, String>> {
        if let Some(result) = self.0.completed.take() {
            return Some(result);
        }
        let task = self.0.task.as_mut()?;
        let waker = self.0.wake.as_ref().unwrap_or(Waker::noop());
        let mut context = Context::from_waker(waker);
        let Poll::Ready(result) = Pin::new(task).poll(&mut context) else {
            return None;
        };
        self.0.task = None;
        Some(result)
    }
}

#[derive(Component)]
pub(crate) struct KeyNamespace(pub(super) NativeKeyAccess);

#[derive(Clone, Copy)]
pub(crate) struct VaultNamespace;

#[derive(Component, Default)]
pub(super) struct KeyAdmission(pub(super) u64);

#[derive(Component, Clone)]
pub(super) struct AcceptedStorage(pub(super) VaultStorage);

#[derive(Component)]
pub(super) struct RepositoryDirectory(pub(super) PathBuf);

#[derive(Component, Clone)]
pub(super) struct KeyCanceled(pub(super) Arc<AtomicBool>);

#[derive(Component, Clone, Copy)]
pub(super) struct KeyPermissions {
    pub(super) load: bool,
    pub(super) observe: bool,
    pub(super) create: bool,
    pub(super) store: bool,
}

#[derive(Component)]
pub(super) struct KeyManifest(pub(super) String);

#[derive(Component)]
pub(super) struct VaultKey;

#[derive(Component)]
pub(super) struct VaultId(pub(super) String);

#[derive(Component)]
struct UnlockedKey(Zeroizing<Vec<u8>>);

#[derive(Component)]
struct Locked;

#[derive(Component)]
struct LockCutoff(u64);

#[derive(Message)]
pub struct LockVault(pub Entity);

#[derive(Component)]
pub(super) struct KeyRequester(pub(super) KeyOrigin);

#[derive(Component)]
pub(super) struct EcsKeyCall;

#[derive(Component)]
pub(super) struct StoreKeyPending;

#[derive(Component)]
pub(super) struct KeyOutcome {
    pub(super) result: Result<Zeroizing<Vec<u8>>, String>,
    pub(super) owner: Option<Entity>,
    pub(super) generation: Option<u64>,
}

#[derive(Component)]
struct KeyReply(ChannelSender<Result<Zeroizing<Vec<u8>>, String>>);

#[derive(Component)]
pub(super) struct LoadKey;

#[derive(Component)]
struct ObserveKey;

#[derive(Component)]
pub(super) struct CreateKey;

#[derive(Component)]
pub(super) struct StoreKey(pub(super) Zeroizing<Vec<u8>>);

#[derive(Component)]
struct KeyWaiting(Entity);

#[derive(Component)]
struct PendingKeyOutcome(Result<Zeroizing<Vec<u8>>, String>);

impl PendingKeyOutcome {
    fn locked() -> Self {
        Self(Err(LOCKED.to_string()))
    }
}

#[derive(Component)]
struct KeyLoading(Entity);

#[derive(Component, Clone)]
struct KeyIo {
    namespace: Entity,
    namespace_generation: u64,
    owner: Entity,
    generation: u64,
    vault_id: String,
    access: NativeKeyAccess,
    path: PathBuf,
    wake: Option<Waker>,
}

#[derive(Component)]
struct ReadReady;

#[derive(Component)]
struct ObserveReady;

#[derive(Component)]
struct GenerateReady;

#[derive(Component)]
struct StoreReady;

#[derive(Component)]
struct StoreBuffer(Zeroizing<Vec<u8>>);
