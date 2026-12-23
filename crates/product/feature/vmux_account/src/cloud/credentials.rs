use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use ring::rand::SecureRandom;
use uuid::Uuid;
use vmux_ecs::JobWake;
use vmux_job::{
    CancelToken, Job, JobOwner, JobOwnership, JobPlugin, JobRequest, JobResult, JobSet,
};
use zeroize::Zeroizing;

use crate::availability::SecureCredentials;
use crate::cloud::transport::NativePeer;
use crate::connection::{KeyMaterial, KeyPrepared, KeyRequest, Rejected};
use crate::control::{StoredKeyPrepared, StoredKeyRequest};
use crate::platform::{AccountPlatform, Host};
use crate::{Connection, Failure, Root, Set};

pub(crate) struct CredentialsPlugin;

impl bevy_app::Plugin for CredentialsPlugin {
    fn build(&self, app: &mut App) {
        if Host::supports_secure_credentials() {
            app.add_plugins((
                JobPlugin::<ReadKey>::default(),
                JobPlugin::<ReadStoredKey>::default(),
            ))
            .add_systems(
                Update,
                offer
                    .in_set(Set::Publish)
                    .run_if(any_with_component::<Root>),
            )
            .add_systems(
                Update,
                (
                    receive.run_if(any_with_component::<JobResult<ReadKey>>),
                    receive_stored.run_if(any_with_component::<JobResult<ReadStoredKey>>),
                )
                    .in_set(JobSet::Apply),
            );
        }
        app.add_systems(
            Update,
            (
                read.run_if(on_message::<KeyRequest>),
                read_stored.run_if(on_message::<StoredKeyRequest>),
            )
                .in_set(Set::Dispatch),
        );
    }
}

fn offer(roots: Query<Entity, (With<Root>, Without<SecureCredentials>)>, mut commands: Commands) {
    for root in &roots {
        commands.entity(root).insert(SecureCredentials);
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
struct ReadKey {
    data: std::path::PathBuf,
    scope: String,
}

#[derive(Clone, Component)]
#[component(immutable)]
struct ReadStoredKey {
    data: std::path::PathBuf,
    scope: String,
}

impl Job for ReadStoredKey {
    type Output = Result<Option<KeyMaterial>, String>;

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err("account credential read canceled".into());
        }
        let Some(bytes) = Host::load_existing_account_credential(self.data, self.scope)? else {
            return Ok(None);
        };
        let id = Uuid::from_slice(&bytes[..16]).map_err(|_| "invalid account device identity")?;
        if id.is_nil() {
            return Err("invalid account device identity".into());
        }
        let mut seed = Zeroizing::new([0u8; 32]);
        seed.copy_from_slice(&bytes[16..]);
        Ok(Some(KeyMaterial {
            id,
            seed,
            reused: true,
        }))
    }
}

fn read_stored(
    mut requests: MessageReader<StoredKeyRequest>,
    active: Query<(), With<NativePeer>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !active.contains(request.entity) {
            continue;
        }
        if !Host::supports_secure_credentials() {
            commands
                .entity(request.entity)
                .insert(StoredKeyPrepared(Some(Err(
                    "secure account credentials are unavailable on this platform".into(),
                ))));
            continue;
        }
        let operation = ReadStoredKey {
            data: request.data.clone(),
            scope: request.scope.clone(),
        };
        commands
            .entity(request.entity)
            .insert((operation.clone(), JobRequest(operation)));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

type StoredResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut JobResult<ReadStoredKey>,
        &'static JobOwner<ReadStoredKey>,
        Option<&'static ChildOf>,
    ),
>;

fn receive_stored(mut results: StoredResults, mut commands: Commands) {
    for (entity, mut result, owner, parent) in &mut results {
        if !owner.accepts(parent) {
            continue;
        }
        let value = match std::mem::replace(&mut result.0, Err("credential result consumed".into()))
        {
            Ok(value) => value,
            Err(error) => Err(error),
        };
        commands
            .entity(entity)
            .insert(StoredKeyPrepared(Some(value)))
            .remove::<JobResult<ReadStoredKey>>()
            .remove::<JobRequest<ReadStoredKey>>()
            .remove::<ReadStoredKey>();
    }
}

impl Job for ReadKey {
    type Output = Result<KeyMaterial, String>;

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err("account credential read canceled".into());
        }
        let mut proposed = Zeroizing::new([0u8; 48]);
        proposed[..16].copy_from_slice(Uuid::new_v4().as_bytes());
        ring::rand::SystemRandom::new()
            .fill(&mut proposed[16..])
            .map_err(|_| "device key generation failed")?;
        let (stored, reused) =
            Host::load_or_create_account_credential(self.data, self.scope, proposed.as_ref())?;
        let id = Uuid::from_slice(&stored[..16]).map_err(|_| "invalid account device identity")?;
        if id.is_nil() {
            return Err("invalid account device identity".into());
        }
        let mut seed = Zeroizing::new([0u8; 32]);
        seed.copy_from_slice(&stored[16..]);
        Ok(KeyMaterial { id, seed, reused })
    }
}

fn read(
    mut requests: MessageReader<KeyRequest>,
    active: Query<(), With<Connection>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !active.contains(request.entity) {
            continue;
        }
        if !Host::supports_secure_credentials() {
            commands
                .entity(request.entity)
                .insert(Rejected(Failure::storage(
                    "secure account credentials are unavailable on this platform".into(),
                )));
            continue;
        }
        let operation = ReadKey {
            data: request.data.clone(),
            scope: request.scope.clone(),
        };
        commands
            .entity(request.entity)
            .insert((operation.clone(), JobRequest(operation)));
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn receive(mut ready: Results, mut commands: Commands) {
    for (entity, mut result, owner, parent) in &mut ready {
        if !owner.accepts(parent) {
            continue;
        }
        let value = std::mem::replace(&mut result.0, Err("credential result consumed".into()));
        match value {
            Ok(key) => {
                commands.entity(entity).insert(KeyPrepared(Some(key)));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::storage(error)));
            }
        }
        commands
            .entity(entity)
            .remove::<JobResult<ReadKey>>()
            .remove::<JobRequest<ReadKey>>()
            .remove::<ReadKey>();
    }
}

type Results<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut JobResult<ReadKey>,
        &'static JobOwner<ReadKey>,
        Option<&'static ChildOf>,
    ),
>;
