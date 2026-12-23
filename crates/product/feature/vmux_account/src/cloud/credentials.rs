use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use ring::rand::SecureRandom;
use uuid::Uuid;
use vmux_ecs::{JobWake, Operation, OperationState};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane,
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
                BlockingTaskPlugin::<ReadKeyOutcome>::default(),
                BlockingTaskPlugin::<ReadStoredKeyOutcome>::default(),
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
                    submit_read_key.run_if(any_with_component::<ReadKey>),
                    submit_read_stored_key.run_if(any_with_component::<ReadStoredKey>),
                )
                    .in_set(JobSet::Submit),
            )
            .add_systems(
                Update,
                (
                    receive.run_if(
                        any_with_component::<ReadKeyOutcome>
                            .or_else(any_with_component::<BlockingTaskFailed<ReadKeyOutcome>>),
                    ),
                    receive_stored.run_if(
                        any_with_component::<ReadStoredKeyOutcome>.or_else(
                            any_with_component::<BlockingTaskFailed<ReadStoredKeyOutcome>>,
                        ),
                    ),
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

#[derive(Component)]
struct ReadKeyOwner(Option<Entity>);

#[derive(Component)]
struct ReadKeyOutcome(Option<Result<KeyMaterial, String>>);

#[derive(Clone, Component)]
#[component(immutable)]
struct ReadStoredKey {
    data: std::path::PathBuf,
    scope: String,
}

#[derive(Component)]
struct ReadStoredKeyOwner(Option<Entity>);

#[derive(Component)]
struct ReadStoredKeyOutcome(Option<Result<Option<KeyMaterial>, String>>);

type PendingReadKey<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ReadKey,
        Option<&'static ChildOf>,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<ReadKeyOutcome>>,
    ),
>;

type PendingReadStoredKey<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ReadStoredKey,
        Option<&'static ChildOf>,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<ReadStoredKeyOutcome>>,
    ),
>;

fn submit_read_stored_key(
    pending: PendingReadStoredKey,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<ReadStoredKey>();
            continue;
        }
        let data = job.data.clone();
        let scope = job.scope.clone();
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = (|| -> Result<Option<KeyMaterial>, String> {
                if cancel.is_canceled() {
                    return Err("account credential read canceled".into());
                }
                let Some(bytes) = Host::load_existing_account_credential(data, scope)? else {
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
        }) {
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
        commands.entity(request.entity).insert(ReadStoredKey {
            data: request.data.clone(),
            scope: request.scope.clone(),
        });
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
        Option<&'static mut ReadStoredKeyOutcome>,
        Option<&'static BlockingTaskFailed<ReadStoredKeyOutcome>>,
        &'static ReadStoredKeyOwner,
        Option<&'static ChildOf>,
    ),
    Or<(
        With<ReadStoredKeyOutcome>,
        With<BlockingTaskFailed<ReadStoredKeyOutcome>>,
    )>,
>;

fn receive_stored(mut results: StoredResults, mut commands: Commands) {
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

fn submit_read_key(pending: PendingReadKey, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<ReadKey>();
            continue;
        }
        let data = job.data.clone();
        let scope = job.scope.clone();
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = (|| -> Result<KeyMaterial, String> {
                if cancel.is_canceled() {
                    return Err("account credential read canceled".into());
                }
                let mut proposed = Zeroizing::new([0u8; 48]);
                proposed[..16].copy_from_slice(Uuid::new_v4().as_bytes());
                ring::rand::SystemRandom::new()
                    .fill(&mut proposed[16..])
                    .map_err(|_| "device key generation failed")?;
                let (stored, reused) =
                    Host::load_or_create_account_credential(data, scope, proposed.as_ref())?;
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
        }) {
            commands.entity(entity).try_remove::<ReadKey>().try_insert((
                OperationState::Running,
                ReadKeyOwner(parent.map(ChildOf::parent)),
            ));
        }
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
        commands.entity(request.entity).insert(ReadKey {
            data: request.data.clone(),
            scope: request.scope.clone(),
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn receive(mut ready: Results, mut commands: Commands) {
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
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::storage(failed.error.to_string())));
            }
            (None, None) => {}
        }
    }
}

type Results<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static mut ReadKeyOutcome>,
        Option<&'static BlockingTaskFailed<ReadKeyOutcome>>,
        &'static ReadKeyOwner,
        Option<&'static ChildOf>,
    ),
    Or<(
        With<ReadKeyOutcome>,
        With<BlockingTaskFailed<ReadKeyOutcome>>,
    )>,
>;
