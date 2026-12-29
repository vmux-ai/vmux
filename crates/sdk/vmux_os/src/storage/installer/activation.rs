use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{JobWake, Operation, OperationAdmitted, OperationPolicy, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, CancelToken,
    JobSet, Lane,
};

use super::store::{PackageDir, PackageStore};
use super::temporary::TemporaryDirectory as Staging;
use crate::installer::package_path::PackageName;

#[derive(Resource)]
struct RegisteredActivationIo;

pub struct ActivationIoPlugin;

impl Plugin for ActivationIoPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<RegisteredActivationIo>() {
            return;
        }
        app.insert_resource(RegisteredActivationIo)
            .add_plugins((
                BlockingTaskPlugin::<EnsurePackagesOutcome>::default(),
                BlockingTaskPlugin::<BackupOutcome>::default(),
                BlockingTaskPlugin::<RestoreOutcome>::default(),
                BlockingTaskPlugin::<ActivateOutcome>::default(),
            ))
            .add_systems(
                Update,
                (
                    submit_ensure_packages,
                    submit_backup,
                    submit_restore,
                    submit_activate,
                )
                    .in_set(JobSet::Submit),
            )
            .add_systems(
                PostUpdate,
                (
                    cleanup_request::<EnsurePackages>,
                    cleanup_request::<Backup>,
                    cleanup_request::<Restore>,
                    cleanup_request::<Activate>,
                )
                    .in_set(JobSet::Cleanup),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn wake_request(world: DeferredWorld, _context: HookContext) {
    if let Some(wake) = world.get_resource::<JobWake>() {
        wake.0.wake_by_ref();
    }
}

fn cleanup_request<In: Component>(
    requests: Query<(Entity, &OperationState), (With<Operation>, With<In>)>,
    mut commands: Commands,
) {
    for (entity, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<In>();
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct EnsurePackages {
    pub path: PathBuf,
}

#[derive(Component)]
pub struct EnsurePackagesOutcome(pub Result<(), String>);

fn submit_ensure_packages(
    pending: Query<
        (
            Entity,
            &EnsurePackages,
            &OperationState,
            Option<&OperationPolicy>,
            Has<OperationAdmitted>,
        ),
        (
            With<Operation>,
            Without<BlockingTaskRunning<EnsurePackagesOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<EnsurePackages>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let path = job.path.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = if cancel.is_canceled() {
                    Err("package activation preparation canceled".into())
                } else {
                    fs::create_dir_all(path).map_err(|error| error.to_string())
                };
                EnsurePackagesOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<EnsurePackages>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Backup {
    pub source: PathBuf,
    pub target: PathBuf,
    pub staging: Staging,
}

#[derive(Component)]
pub struct BackupOutcome(pub Result<BackedUp, String>);

fn submit_backup(
    pending: Query<
        (
            Entity,
            &Backup,
            &OperationState,
            Option<&OperationPolicy>,
            Has<OperationAdmitted>,
        ),
        (With<Operation>, Without<BlockingTaskRunning<BackupOutcome>>),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Backup>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| {
                    if cancel.is_canceled() {
                        return Err("package backup canceled".into());
                    }
                    let _staging = job.staging;
                    match job.target.symlink_metadata() {
                        Ok(_) => return Err("package backup target already exists".into()),
                        Err(error) if error.kind() == ErrorKind::NotFound => {}
                        Err(error) => return Err(error.to_string()),
                    }
                    match fs::rename(job.source, job.target) {
                        Ok(()) => Ok(BackedUp(true)),
                        Err(error) if error.kind() == ErrorKind::NotFound => Ok(BackedUp(false)),
                        Err(error) => Err(error.to_string()),
                    }
                })();
                BackupOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Backup>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Clone, Copy)]
pub struct BackedUp(pub bool);

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Restore {
    pub source: PathBuf,
    pub target: PathBuf,
    pub staging: Staging,
}

#[derive(Component)]
pub struct RestoreOutcome(pub Result<(), String>);

fn submit_restore(
    pending: Query<
        (
            Entity,
            &Restore,
            &OperationState,
            Option<&OperationPolicy>,
            Has<OperationAdmitted>,
        ),
        (
            With<Operation>,
            Without<BlockingTaskRunning<RestoreOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Restore>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let result = (|| {
                    let _staging = job.staging;
                    match job.target.symlink_metadata() {
                        Ok(_) => return Err("package restore target already exists".into()),
                        Err(error) if error.kind() == ErrorKind::NotFound => {}
                        Err(error) => return Err(error.to_string()),
                    }
                    fs::rename(job.source, job.target).map_err(|error| error.to_string())
                })();
                RestoreOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Restore>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Activate {
    pub store: PackageStore,
    pub name: PackageName,
    pub staging: Staging,
}

#[derive(Component)]
pub struct ActivateOutcome(pub Result<(), String>);

fn submit_activate(
    pending: Query<
        (
            Entity,
            &Activate,
            &OperationState,
            Option<&OperationPolicy>,
            Has<OperationAdmitted>,
        ),
        (
            With<Operation>,
            Without<BlockingTaskRunning<ActivateOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Activate>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = if cancel.is_canceled() {
                    Err("package activation canceled".into())
                } else {
                    fs::rename(
                        job.staging.path.join("package"),
                        PackageDir::from((&job.store, &job.name)).0,
                    )
                    .map_err(|error| error.to_string())
                };
                ActivateOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Activate>()
                .try_insert(OperationState::Running);
        }
    }
}
