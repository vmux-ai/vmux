use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::futures_lite::future;
use vmux_ecs::{EntityTarget, Generation, GenerationPlugin};
use zeroize::Zeroizing;

use crate::storage::VaultStorage;
pub(crate) use crate::storage::keys::port::KeyPort;
use crate::storage::keys::port::{KeyIngress, KeyOrigin, KeyPortIo};
use crate::storage::keys::{LOCKED, NativeKeyAccess};
use call::NativeCall;

mod admit;
mod call;
mod execute;
#[cfg(test)]
mod tests;

pub(super) struct KeyAuthorityPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct KeyAuthoritySet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum KeyPhase {
    Admit,
    Execute,
}

impl Plugin for KeyAuthorityPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<GenerationPlugin<VaultNamespace>>() {
            app.add_plugins(GenerationPlugin::<VaultNamespace>::default());
        }
        if !app.is_plugin_added::<GenerationPlugin<VaultKey>>() {
            app.add_plugins(GenerationPlugin::<VaultKey>::default());
        }
        app.add_message::<LockVault>()
            .configure_sets(
                Update,
                (KeyPhase::Admit, KeyPhase::Execute)
                    .chain()
                    .in_set(KeyAuthoritySet)
                    .after(super::RuntimeSet)
                    .before(super::OperationSet),
            )
            .add_plugins((admit::AdmitPlugin, execute::ExecutePlugin));
    }
}

pub(crate) struct NativeCallPoll<'a, T: Send + 'static>(pub(crate) &'a mut NativeCall<T>);

impl<T: Send + 'static> NativeCallPoll<'_, T> {
    pub(crate) fn poll(&mut self) -> Option<Result<T, String>> {
        if let Some(result) = self.0.completed.take() {
            return Some(result);
        }
        let task = self.0.task.as_mut()?;
        let result = match self.0.wake.as_ref() {
            Some(wake) => {
                let mut context = Context::from_waker(wake);
                match Pin::new(task).poll(&mut context) {
                    Poll::Ready(result) => result,
                    Poll::Pending => return None,
                }
            }
            None => future::block_on(future::poll_once(task))?,
        };
        self.0.task = None;
        Some(result)
    }
}

#[derive(Component)]
pub(crate) struct KeyNamespace(pub(super) NativeKeyAccess);

pub(super) struct KeyNamespacePort<'a>(pub(super) &'a KeyNamespace);

impl KeyNamespacePort<'_> {
    pub(super) fn open(
        &self,
        namespace: Entity,
        generation: u64,
        admission: &mut KeyAdmission,
        operation: Entity,
        wake: Option<Waker>,
    ) -> (KeyPort, KeyIngress) {
        let _ = &self.0;
        admission.0 = admission.0.wrapping_add(1).max(1);
        KeyPortIo::open(
            KeyOrigin {
                operation,
                namespace,
                generation,
                admission: admission.0,
            },
            wake,
        )
    }
}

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
pub(super) struct EcsKeyRequest;

#[derive(Component)]
pub(super) struct StoreRequest;

#[derive(Component)]
pub(super) struct KeyOutcome {
    pub(super) result: Result<Zeroizing<Vec<u8>>, String>,
    pub(super) owner: Option<Entity>,
    pub(super) generation: Option<u64>,
}

#[derive(Component)]
struct KeyReply(crossbeam_channel::Sender<Result<Zeroizing<Vec<u8>>, String>>);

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
struct KeyResult(Result<Zeroizing<Vec<u8>>, String>);

impl KeyResult {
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

struct KeyIoWake<'a>(&'a KeyIo);

impl KeyIoWake<'_> {
    fn notify(&self) {
        if let Some(wake) = &self.0.wake {
            wake.wake_by_ref();
        }
    }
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

#[derive(SystemParam)]
struct KeyAuthority<'w, 's> {
    ports: Query<
        'w,
        's,
        (
            &'static KeyPort,
            &'static KeyPermissions,
            Option<&'static KeyCanceled>,
        ),
    >,
    namespaces: Query<'w, 's, (&'static KeyNamespace, &'static Generation<VaultNamespace>)>,
    owners: Query<
        'w,
        's,
        (
            &'static VaultId,
            &'static Generation<VaultKey>,
            Option<&'static LockCutoff>,
        ),
        With<VaultKey>,
    >,
    requests: Query<
        'w,
        's,
        (
            Entity,
            &'static KeyRequester,
            Option<&'static EntityTarget<VaultKey>>,
            Option<&'static KeyWaiting>,
            Has<LoadKey>,
            Has<ObserveKey>,
            Has<CreateKey>,
            Has<StoreRequest>,
        ),
    >,
    ios: Query<'w, 's, &'static KeyIo>,
}

impl KeyAuthority<'_, '_> {
    fn origin_valid(&self, origin: KeyOrigin) -> bool {
        let Ok((port, _, canceled)) = self.ports.get(origin.operation) else {
            return false;
        };
        if port.origin != origin || canceled.is_some_and(|c| c.0.load(Ordering::Acquire)) {
            return false;
        }
        self.namespaces
            .get(origin.namespace)
            .is_ok_and(|(_, generation)| generation.value() == origin.generation)
    }

    fn request_valid(&self, request: Entity) -> bool {
        let Ok((_, requester, target, _, is_load, is_observe, is_create, is_store)) =
            self.requests.get(request)
        else {
            return false;
        };
        if !self.origin_valid(requester.0) {
            return false;
        }
        let Ok((_, permissions, _)) = self.ports.get(requester.0.operation) else {
            return false;
        };
        let allowed = (is_load && permissions.load)
            || (is_observe && permissions.observe)
            || (is_create && permissions.create)
            || (is_store && permissions.store);
        if !allowed {
            return false;
        }
        if let Some(target) = target {
            let Ok((_, _, cutoff)) = self.owners.get(target.entity()) else {
                return false;
            };
            if cutoff.is_some_and(|cutoff| requester.0.admission <= cutoff.0) {
                return false;
            }
        }
        true
    }

    fn io_current(&self, io: &KeyIo) -> bool {
        self.namespaces
            .get(io.namespace)
            .is_ok_and(|(_, generation)| generation.value() == io.namespace_generation)
            && self
                .owners
                .get(io.owner)
                .is_ok_and(|(_, generation, _)| generation.value() == io.generation)
    }

    fn io_accepted(&self, io: &KeyIo, job: Entity) -> bool {
        if !self.io_current(io) {
            return false;
        }
        self.requests
            .iter()
            .any(|(entity, _, _, waiting, _, _, _, _)| {
                waiting.is_some_and(|w| w.0 == job) && self.request_valid(entity)
            })
    }

    fn io_accepted_write(&self, io: &KeyIo, job: Entity) -> bool {
        if !self.io_current(io) {
            return false;
        }
        for (entity, requester, _, waiting, _, _, is_create, is_store) in &self.requests {
            if waiting.is_none_or(|w| w.0 != job) || !self.request_valid(entity) {
                continue;
            }
            let Ok((_, permissions, _)) = self.ports.get(requester.0.operation) else {
                continue;
            };
            if (is_create && permissions.create) || (is_store && permissions.store) {
                return true;
            }
        }
        false
    }

    fn io_capture(&self, origin: KeyOrigin, owner: Entity) -> Option<KeyIo> {
        let (access, _) = self.namespaces.get(origin.namespace).ok()?;
        let (vault_id, generation, _) = self.owners.get(owner).ok()?;
        let (port, _, _) = self.ports.get(origin.operation).ok()?;
        Some(KeyIo {
            namespace: origin.namespace,
            namespace_generation: origin.generation,
            owner,
            generation: generation.value(),
            path: access.0.path(&vault_id.0),
            vault_id: vault_id.0.clone(),
            access: access.0.clone(),
            wake: port.wake.clone(),
        })
    }

    fn io_claimed(&self, path: &Path) -> bool {
        self.ios.iter().any(|io| io.path == path)
    }
}
