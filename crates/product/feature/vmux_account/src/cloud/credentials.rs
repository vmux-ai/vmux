use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use ring::rand::{SecureRandom, SystemRandom};
use uuid::Uuid;
use vmux_ecs::{JobWake, Operation, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning,
    BlockingTaskSpawned, CancelToken, JobSet, Lane,
};
use zeroize::Zeroizing;

use crate::availability::SecureCredentials;
use crate::cloud::transport::NativePeer;
use crate::connection::{KeyMaterial, KeyPrepared, KeyRequest, Rejected};
use crate::control::{StoredKeyPrepared, StoredKeyRequest};
use crate::platform::{
    AccountCredentialMaterial, ExistingAccountCredential, SUPPORTS_SECURE_CREDENTIALS,
};
use crate::{Connection, Failure, FailureKind, Root, Set};

pub(crate) struct CredentialsPlugin;

impl bevy_app::Plugin for CredentialsPlugin {
    fn build(&self, app: &mut App) {
        if SUPPORTS_SECURE_CREDENTIALS {
            app.add_plugins((
                BlockingTaskPlugin::<ReadKeyOutcome>::default(),
                BlockingTaskPlugin::<ReadStoredKeyOutcome>::default(),
            ))
            .add_systems(Update, offer.in_set(Set::Publish))
            .add_systems(
                Update,
                (submit_read_key, submit_read_stored_key).in_set(JobSet::Submit),
            )
            .add_systems(Update, (receive, receive_stored).in_set(JobSet::Apply));
        }
        app.add_systems(Update, (read, read_stored).in_set(Set::Dispatch));
    }
}

fn offer(
    roots: Populated<Entity, (With<Root>, Without<SecureCredentials>)>,
    mut commands: Commands,
) {
    for root in &roots {
        commands.entity(root).insert(SecureCredentials);
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
struct ReadKey {
    data: PathBuf,
    scope: String,
}

#[derive(Component)]
struct ReadKeyOwner(Option<Entity>);

#[derive(Component)]
struct ReadKeyOutcome(Option<Result<KeyMaterial, String>>);

#[derive(Clone, Component)]
#[component(immutable)]
struct ReadStoredKey {
    data: PathBuf,
    scope: String,
}

#[derive(Component)]
struct ReadStoredKeyOwner(Option<Entity>);

#[derive(Component)]
struct ReadStoredKeyOutcome(Option<Result<Option<KeyMaterial>, String>>);

fn submit_read_stored_key(
    pending: Populated<
        (Entity, &ReadStoredKey, Option<&ChildOf>, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<ReadStoredKeyOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<ReadStoredKey>();
            continue;
        }
        let data = job.data.clone();
        let scope = job.scope.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| -> Result<Option<KeyMaterial>, String> {
                    if cancel.is_canceled() {
                        return Err("account credential read canceled".into());
                    }
                    let Some(bytes) = ExistingAccountCredential::try_from((data, scope))?.0 else {
                        return Ok(None);
                    };
                    let id = Uuid::from_slice(&bytes[..16])
                        .map_err(|_| "invalid account device identity")?;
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
                })();
                ReadStoredKeyOutcome(Some(result))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<ReadStoredKey>()
                .try_insert((
                    OperationState::Running,
                    ReadStoredKeyOwner(parent.map(ChildOf::parent)),
                ));
        }
    }
}

fn read_stored(
    mut requests: PopulatedMessageReader<StoredKeyRequest>,
    active: Query<(), With<NativePeer>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !active.contains(request.entity) {
            continue;
        }
        if !SUPPORTS_SECURE_CREDENTIALS {
            commands
                .entity(request.entity)
                .insert(StoredKeyPrepared(Some(Err(
                    "secure account credentials are unavailable on this platform".into(),
                ))));
            continue;
        }
        commands.entity(request.entity).insert(ReadStoredKey {
            data: request.data.clone(),
            scope: request.scope.clone(),
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn receive_stored(
    mut results: Populated<
        (
            Entity,
            Option<&mut ReadStoredKeyOutcome>,
            Option<&BlockingTaskFailed<ReadStoredKeyOutcome>>,
            &ReadStoredKeyOwner,
            Option<&ChildOf>,
        ),
        Or<(
            With<ReadStoredKeyOutcome>,
            With<BlockingTaskFailed<ReadStoredKeyOutcome>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, owner, parent) in &mut results {
        commands.entity(entity).remove::<(
            ReadStoredKeyOutcome,
            BlockingTaskFailed<ReadStoredKeyOutcome>,
            ReadStoredKeyOwner,
            ReadStoredKey,
        )>();
        if owner.0 != parent.map(ChildOf::parent) {
            continue;
        }
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("credential result consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands
            .entity(entity)
            .insert(StoredKeyPrepared(Some(value)));
    }
}

fn submit_read_key(
    pending: Populated<
        (Entity, &ReadKey, Option<&ChildOf>, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<ReadKeyOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<ReadKey>();
            continue;
        }
        let data = job.data.clone();
        let scope = job.scope.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| -> Result<KeyMaterial, String> {
                    if cancel.is_canceled() {
                        return Err("account credential read canceled".into());
                    }
                    let mut proposed = Zeroizing::new([0u8; 48]);
                    proposed[..16].copy_from_slice(Uuid::new_v4().as_bytes());
                    SystemRandom::new()
                        .fill(&mut proposed[16..])
                        .map_err(|_| "device key generation failed")?;
                    let (stored, reused) =
                        AccountCredentialMaterial::try_from((data, scope, proposed.as_ref()))?.0;
                    let id = Uuid::from_slice(&stored[..16])
                        .map_err(|_| "invalid account device identity")?;
                    if id.is_nil() {
                        return Err("invalid account device identity".into());
                    }
                    let mut seed = Zeroizing::new([0u8; 32]);
                    seed.copy_from_slice(&stored[16..]);
                    Ok(KeyMaterial { id, seed, reused })
                })();
                ReadKeyOutcome(Some(result))
            },
        ))
        .0
        {
            commands.entity(entity).try_remove::<ReadKey>().try_insert((
                OperationState::Running,
                ReadKeyOwner(parent.map(ChildOf::parent)),
            ));
        }
    }
}

fn read(
    mut requests: PopulatedMessageReader<KeyRequest>,
    active: Query<(), With<Connection>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !active.contains(request.entity) {
            continue;
        }
        if !SUPPORTS_SECURE_CREDENTIALS {
            commands
                .entity(request.entity)
                .insert(Rejected(Failure::from((
                    FailureKind::Storage,
                    "secure account credentials are unavailable on this platform".into(),
                ))));
            continue;
        }
        commands.entity(request.entity).insert(ReadKey {
            data: request.data.clone(),
            scope: request.scope.clone(),
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn receive(
    mut ready: Populated<
        (
            Entity,
            Option<&mut ReadKeyOutcome>,
            Option<&BlockingTaskFailed<ReadKeyOutcome>>,
            &ReadKeyOwner,
            Option<&ChildOf>,
        ),
        Or<(
            With<ReadKeyOutcome>,
            With<BlockingTaskFailed<ReadKeyOutcome>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, owner, parent) in &mut ready {
        commands.entity(entity).remove::<(
            ReadKeyOutcome,
            BlockingTaskFailed<ReadKeyOutcome>,
            ReadKeyOwner,
            ReadKey,
        )>();
        if owner.0 != parent.map(ChildOf::parent) {
            continue;
        }
        match (outcome, failed) {
            (Some(mut outcome), _) => {
                let value = outcome
                    .0
                    .take()
                    .unwrap_or_else(|| Err("credential result consumed".into()));
                commands.entity(entity).insert(KeyPrepared(Some(value)));
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert(Rejected(Failure::from((
                    FailureKind::Storage,
                    failed.error.to_string(),
                ))));
            }
            (None, None) => {}
        }
    }
}
