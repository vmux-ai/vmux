use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{JobWake, Operation, OperationPolicy, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskSpawned, CancelToken, JobSet, Lane,
};
use vmux_path::PathIdentity;

use crate::installer::package_path::{PackageName, PackagePath};
use crate::platform::installer::CopiedBinMatched;
use crate::storage::installer::store::{
    BinLinkRequest, BinLinked, PackageRemoved, PackageStore, Receipt, ReceiptWritten,
};
use crate::storage::installer::temporary::TemporaryDirectory;
use crate::storage::installer::{PendingJobData, PendingJobFilter};

pub(super) struct PackageIoPlugin;

impl Plugin for PackageIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<WriteReceiptOutcome>::default(),
            BlockingTaskPlugin::<LinkOutcome>::default(),
            BlockingTaskPlugin::<RemoveOutcome>::default(),
            BlockingTaskPlugin::<UnlinkOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_write_receipt,
                submit_link,
                submit_remove,
                submit_unlink,
            )
                .in_set(JobSet::Submit),
        )
        .add_systems(
            PostUpdate,
            (
                cleanup_request::<WriteReceipt>,
                cleanup_request::<Link>,
                cleanup_request::<Remove>,
                cleanup_request::<Unlink>,
            )
                .in_set(JobSet::Cleanup),
        );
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
pub struct WriteReceipt {
    pub directory: PathBuf,
    pub receipt: Receipt,
    pub staging: Option<TemporaryDirectory>,
}

#[derive(Component)]
pub struct WriteReceiptOutcome(pub Result<(), String>);

fn submit_write_receipt(
    pending: Query<PendingJobData<WriteReceipt>, PendingJobFilter<WriteReceiptOutcome>>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for item in &pending {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) {
            commands.entity(item.entity).try_remove::<WriteReceipt>();
            continue;
        }
        if item.policy == Some(&OperationPolicy::SerializePerTarget) && !item.admitted {
            continue;
        }
        let job = item.job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            item.entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = if cancel.is_canceled() {
                    Err("package receipt write canceled".into())
                } else {
                    let _staging = job.staging;
                    fs::create_dir_all(&job.directory)
                        .map_err(|error| error.to_string())
                        .and_then(|()| {
                            ReceiptWritten::try_from((job.directory.as_path(), &job.receipt))
                                .map(|_| ())
                                .map_err(|error| error.to_string())
                        })
                };
                WriteReceiptOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(item.entity)
                .try_remove::<WriteReceipt>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Link {
    pub store: PackageStore,
    pub package: PackageName,
    pub file: PackagePath,
    pub name: PackageName,
}

#[derive(Component)]
pub struct LinkOutcome(pub Result<(), String>);

fn submit_link(
    pending: Query<PendingJobData<Link>, PendingJobFilter<LinkOutcome>>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for item in &pending {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) {
            commands.entity(item.entity).try_remove::<Link>();
            continue;
        }
        if item.policy == Some(&OperationPolicy::SerializePerTarget) && !item.admitted {
            continue;
        }
        let job = item.job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            item.entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = if cancel.is_canceled() {
                    Err("package bin linking canceled".into())
                } else {
                    BinLinked::try_from(BinLinkRequest {
                        store: &job.store,
                        package: &job.package,
                        file: &job.file,
                        link_name: &job.name,
                    })
                    .map(|_| ())
                    .map_err(|error| error.to_string())
                };
                LinkOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(item.entity)
                .try_remove::<Link>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Remove {
    pub store: PackageStore,
    pub name: PackageName,
}

#[derive(Component)]
pub struct RemoveOutcome(pub Result<(), String>);

fn submit_remove(
    pending: Query<PendingJobData<Remove>, PendingJobFilter<RemoveOutcome>>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for item in &pending {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) {
            commands.entity(item.entity).try_remove::<Remove>();
            continue;
        }
        if item.policy == Some(&OperationPolicy::SerializePerTarget) && !item.admitted {
            continue;
        }
        let job = item.job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            item.entity,
            Lane::Long,
            move |cancel: CancelToken| {
                let result = if cancel.is_canceled() {
                    Err("package removal canceled".into())
                } else {
                    PackageRemoved::try_from((&job.store, &job.name))
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                };
                RemoveOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(item.entity)
                .try_remove::<Remove>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Unlink {
    pub path: PathBuf,
    pub expected: PathBuf,
}

#[derive(Component)]
pub struct UnlinkOutcome(pub Result<(), String>);

fn submit_unlink(
    pending: Query<PendingJobData<Unlink>, PendingJobFilter<UnlinkOutcome>>,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for item in &pending {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) {
            commands.entity(item.entity).try_remove::<Unlink>();
            continue;
        }
        if item.policy == Some(&OperationPolicy::SerializePerTarget) && !item.admitted {
            continue;
        }
        let job = item.job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            item.entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let resolve_target = |path: &Path| {
                    let Some(parent) = path.parent() else {
                        return path.to_path_buf();
                    };
                    let parent = PathIdentity::resolve(parent).as_path().to_path_buf();
                    match path.file_name() {
                        Some(name) => parent.join(name),
                        None => parent,
                    }
                };
                let result = (|| {
                    if cancel.is_canceled() {
                        return Err("package bin unlink canceled".into());
                    }
                    let metadata = match job.path.symlink_metadata() {
                        Ok(metadata) => metadata,
                        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
                        Err(error) => return Err(error.to_string()),
                    };
                    if metadata.file_type().is_symlink() {
                        let target = fs::read_link(&job.path).map_err(|error| error.to_string())?;
                        let target = if target.is_absolute() {
                            target
                        } else {
                            job.path.parent().unwrap_or(Path::new("/")).join(target)
                        };
                        if resolve_target(&target) != resolve_target(&job.expected) {
                            return Ok(());
                        }
                    } else if !CopiedBinMatched::from((
                        job.path.as_path(),
                        job.expected.as_path(),
                        &metadata,
                    ))
                    .0
                    {
                        return Ok(());
                    }
                    match fs::remove_file(job.path) {
                        Ok(()) => Ok(()),
                        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
                        Err(error) => Err(error.to_string()),
                    }
                })();
                UnlinkOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(item.entity)
                .try_remove::<Unlink>()
                .try_insert(OperationState::Running);
        }
    }
}
