use std::path::PathBuf;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_job::BlockingTaskFailed;

use crate::package_path::PackageName;
use crate::storage::activation::{
    Activate, ActivateOutcome, ActivationIoPlugin, Backup, BackupOutcome, EnsurePackages,
    EnsurePackagesOutcome, Restore, RestoreOutcome,
};
use crate::storage::store::PackageStore;
use crate::storage::temporary::TemporaryDirectory as Staging;

pub struct PackageActivationPlugin;

#[vmux_ecs::system_set]
pub struct ActivationSet;

impl Plugin for PackageActivationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ActivationIoPlugin)
            .add_message::<Retry>()
            .add_observer(start)
            .add_systems(
                Update,
                (
                    cancel, prepared, backed_up, committed, restored, retry, orphan,
                )
                    .chain()
                    .in_set(ActivationSet)
                    .before(vmux_job::JobSet::Submit),
            )
            .add_systems(PostUpdate, wake);
    }
}

#[derive(Message)]
pub struct Retry {
    pub entity: Entity,
}

fn start(trigger: On<Add<Request>>, requests: Query<&Request>, mut commands: Commands) {
    let entity = trigger.event_target();
    if let Ok(request) = requests.get(entity) {
        commands.entity(entity).insert((
            PreparingActivation,
            EnsurePackages {
                path: request.store.packages_dir(),
            },
        ));
    }
}

#[derive(Component)]
pub struct Request {
    pub owner: Entity,
    pub store: PackageStore,
    pub name: PackageName,
    pub backup: PathBuf,
}

#[derive(Component)]
struct PreparingActivation;

#[derive(Component)]
struct BackingUp;

#[derive(Component)]
struct BackupMoved(bool);

#[derive(Component)]
struct CommittingActivation;

#[derive(Component)]
struct RestoringActivation;

#[derive(Component)]
struct ActivationCanceled;

#[derive(Component)]
struct ActivationError(String);

#[derive(Component)]
pub struct RestoreFailed;

#[derive(Component)]
pub struct Completed(pub Result<(), String>);

fn cancel(
    activations: Query<(Entity, &Request), Without<ActivationCanceled>>,
    owners: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, activation) in &activations {
        if !owners
            .get(activation.owner)
            .is_ok_and(|state| *state == OperationState::Running)
        {
            commands.entity(entity).insert(ActivationCanceled);
        }
    }
}

type PreparedActivationActivations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        &'static Staging,
        Option<&'static EnsurePackagesOutcome>,
        Option<&'static BlockingTaskFailed<EnsurePackagesOutcome>>,
        Has<ActivationCanceled>,
    ),
    (
        With<PreparingActivation>,
        Or<(
            With<EnsurePackagesOutcome>,
            With<BlockingTaskFailed<EnsurePackagesOutcome>>,
        )>,
    ),
>;

fn prepared(activations: PreparedActivationActivations<'_, '_>, mut commands: Commands) {
    for (entity, activation, staging, outcome, failed, canceled) in &activations {
        commands.entity(entity).remove::<(
            PreparingActivation,
            EnsurePackagesOutcome,
            BlockingTaskFailed<EnsurePackagesOutcome>,
        )>();
        match (outcome, failed) {
            (Some(EnsurePackagesOutcome(Ok(()))), _) if !canceled => {
                commands.entity(entity).insert((
                    BackingUp,
                    Backup {
                        source: activation.store.package_dir(&activation.name),
                        target: activation.backup.clone(),
                        staging: staging.clone(),
                    },
                ));
            }
            (Some(EnsurePackagesOutcome(Ok(()))), _) => {
                commands
                    .entity(entity)
                    .insert(Completed(Err("package activation canceled".into())));
            }
            (Some(EnsurePackagesOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert(Completed(Err(error.clone())));
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(Completed(Err(failed.error.to_string())));
            }
            (None, None) => {}
        }
    }
}

type BackedUpActivations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        &'static Staging,
        Option<&'static BackupOutcome>,
        Option<&'static BlockingTaskFailed<BackupOutcome>>,
        Has<ActivationCanceled>,
    ),
    (
        With<BackingUp>,
        Or<(With<BackupOutcome>, With<BlockingTaskFailed<BackupOutcome>>)>,
    ),
>;

fn backed_up(activations: BackedUpActivations<'_, '_>, mut commands: Commands) {
    for (entity, activation, staging, outcome, failed, canceled) in &activations {
        commands
            .entity(entity)
            .remove::<(BackingUp, BackupOutcome, BlockingTaskFailed<BackupOutcome>)>();
        let moved = match (outcome, failed) {
            (Some(BackupOutcome(Ok(moved))), _) => moved.0,
            (Some(BackupOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert(Completed(Err(error.clone())));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(Completed(Err(failed.error.to_string())));
                continue;
            }
            (None, None) => continue,
        };
        commands.entity(entity).insert(BackupMoved(moved));
        if !canceled {
            commands.entity(entity).insert((
                CommittingActivation,
                Activate {
                    store: activation.store.clone(),
                    name: activation.name.clone(),
                    staging: staging.clone(),
                },
            ));
        } else if moved {
            commands.entity(entity).insert((
                ActivationError("package activation canceled".into()),
                RestoringActivation,
                Restore {
                    source: activation.backup.clone(),
                    target: activation.store.package_dir(&activation.name),
                    staging: staging.clone(),
                },
            ));
        } else {
            commands
                .entity(entity)
                .insert(Completed(Err("package activation canceled".into())));
        }
    }
}

type CommittedActivations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        &'static Staging,
        &'static BackupMoved,
        Option<&'static ActivateOutcome>,
        Option<&'static BlockingTaskFailed<ActivateOutcome>>,
    ),
    (
        With<CommittingActivation>,
        Or<(
            With<ActivateOutcome>,
            With<BlockingTaskFailed<ActivateOutcome>>,
        )>,
    ),
>;

fn committed(activations: CommittedActivations<'_, '_>, mut commands: Commands) {
    for (entity, activation, staging, backup, outcome, failed) in &activations {
        commands.entity(entity).remove::<(
            CommittingActivation,
            ActivateOutcome,
            BlockingTaskFailed<ActivateOutcome>,
        )>();
        let error = match (outcome, failed) {
            (Some(ActivateOutcome(Ok(()))), _) => {
                commands.entity(entity).insert(Completed(Ok(())));
                continue;
            }
            (Some(ActivateOutcome(Err(error))), _) => error.clone(),
            (None, Some(failed)) => failed.error.to_string(),
            (None, None) => continue,
        };
        if backup.0 {
            commands.entity(entity).insert((
                ActivationError(error),
                RestoringActivation,
                Restore {
                    source: activation.backup.clone(),
                    target: activation.store.package_dir(&activation.name),
                    staging: staging.clone(),
                },
            ));
        } else {
            commands.entity(entity).insert(Completed(Err(error)));
        }
    }
}

type RestoredActivations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ActivationError,
        Option<&'static RestoreOutcome>,
        Option<&'static BlockingTaskFailed<RestoreOutcome>>,
    ),
    (
        With<RestoringActivation>,
        Or<(
            With<RestoreOutcome>,
            With<BlockingTaskFailed<RestoreOutcome>>,
        )>,
    ),
>;

fn restored(activations: RestoredActivations<'_, '_>, mut commands: Commands) {
    for (entity, original, outcome, failed) in &activations {
        commands.entity(entity).remove::<(
            RestoringActivation,
            RestoreOutcome,
            BlockingTaskFailed<RestoreOutcome>,
        )>();
        let error = match (outcome, failed) {
            (Some(RestoreOutcome(Ok(()))), _) => {
                commands
                    .entity(entity)
                    .insert(Completed(Err(original.0.clone())));
                continue;
            }
            (Some(RestoreOutcome(Err(error))), _) => error.clone(),
            (None, Some(failed)) => failed.error.to_string(),
            (None, None) => continue,
        };
        let failure = format!("{}; package backup restore failed: {error}", original.0);
        let operation_error = vmux_ecs::OperationError::new(failure)
            .unwrap_or_else(|_| vmux_ecs::OperationError("package backup restore failed".into()));
        commands
            .entity(entity)
            .insert((RestoreFailed, operation_error));
    }
}

fn retry(
    mut requests: MessageReader<Retry>,
    activations: Query<(&Request, &Staging), With<RestoreFailed>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((activation, staging)) = activations.get(request.entity) else {
            continue;
        };
        commands
            .entity(request.entity)
            .remove::<(RestoreFailed, vmux_ecs::OperationError)>()
            .insert((
                RestoringActivation,
                Restore {
                    source: activation.backup.clone(),
                    target: activation.store.package_dir(&activation.name),
                    staging: staging.clone(),
                },
            ));
    }
}

fn orphan(
    activations: Query<(Entity, &Request), With<Completed>>,
    owners: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, activation) in &activations {
        if !owners.contains(activation.owner) {
            commands.entity(entity).try_despawn();
        }
    }
}

type WakeReady<'w, 's> = Query<'w, 's, Entity, Or<(Added<Completed>, Added<RestoreFailed>)>>;

fn wake(ready: WakeReady<'_, '_>, wake: Option<Res<vmux_ecs::JobWake>>) {
    if !ready.is_empty()
        && let Some(wake) = wake
    {
        wake.0.wake_by_ref();
    }
}
