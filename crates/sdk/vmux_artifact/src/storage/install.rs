use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::{JobWake, OperationPolicy, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, JobSet, Lane};

use crate::package_path::{PackageName, PackagePath};
use crate::platform::{CopiedBinMatched, ExecutableMarked};

use super::archive::ArchiveKind;
use super::download::{self, RemoteArtifact};
use super::store::{PackageStore, Receipt, ReceiptFile};
use super::temporary::TemporaryDirectory;
use super::{CleanupJobData, CleanupJobFilter, PendingJobData, PendingJobFilter};

#[derive(Resource)]
struct RegisteredInstallIo;

pub struct InstallIoPlugin;

impl Plugin for InstallIoPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<RegisteredInstallIo>() {
            return;
        }
        app.insert_resource(RegisteredInstallIo)
            .add_plugins((
                BlockingTaskPlugin::<PrepareOutcome>::default(),
                BlockingTaskPlugin::<DownloadOutcome>::default(),
                BlockingTaskPlugin::<ExtractOutcome>::default(),
                BlockingTaskPlugin::<MakeExecutableOutcome>::default(),
                BlockingTaskPlugin::<WriteReceiptOutcome>::default(),
                BlockingTaskPlugin::<LinkOutcome>::default(),
                BlockingTaskPlugin::<RemoveOutcome>::default(),
                BlockingTaskPlugin::<UnlinkOutcome>::default(),
            ))
            .add_systems(
                Update,
                (
                    submit_prepare,
                    submit_download,
                    submit_extract,
                    submit_make_executable,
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
                    cleanup_request::<Prepare>,
                    cleanup_request::<Download>,
                    cleanup_request::<Extract>,
                    cleanup_request::<MakeExecutable>,
                    cleanup_request::<WriteReceipt>,
                    cleanup_request::<Link>,
                    cleanup_request::<Remove>,
                    cleanup_request::<Unlink>,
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
    requests: Query<CleanupJobData, CleanupJobFilter<In>>,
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
pub struct Prepare {
    pub staging: TemporaryDirectory,
}

#[derive(Component)]
pub struct PrepareOutcome(pub Result<(), String>);

fn submit_prepare(
    pending: Query<PendingJobData<Prepare>, PendingJobFilter<PrepareOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Prepare>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let staging = job.staging.clone();
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = if cancel.is_canceled() {
                Err("package preparation canceled".into())
            } else {
                std::fs::create_dir_all(staging.path.join("package"))
                    .map_err(|error| error.to_string())
            };
            PrepareOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<Prepare>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Download {
    pub artifact: RemoteArtifact,
    pub staging: TemporaryDirectory,
    pub relative: PathBuf,
    pub progress: crossbeam_channel::Sender<Transferred>,
    pub wake: Option<std::task::Waker>,
}

#[derive(Component)]
pub struct DownloadOutcome(pub Result<(), String>);

pub struct Transferred {
    pub bytes: u64,
    pub total: Option<u64>,
}

fn submit_download(
    pending: Query<PendingJobData<Download>, PendingJobFilter<DownloadOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Download>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Process, move |cancel| {
            let mut updated: Option<std::time::Instant> = None;
            let result = job
                .artifact
                .download_to_with_cancel(
                    &job.staging.path.join(job.relative),
                    download::PACKAGE_MAX_BYTES,
                    |bytes, total| {
                        if updated
                            .is_none_or(|at| at.elapsed() >= std::time::Duration::from_millis(150))
                            || total == Some(bytes)
                        {
                            let _ = job.progress.try_send(Transferred { bytes, total });
                            if let Some(wake) = &job.wake {
                                wake.wake_by_ref();
                            }
                            updated = Some(std::time::Instant::now());
                        }
                    },
                    cancel.checker(),
                )
                .map_err(|error| error.to_string());
            DownloadOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<Download>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct Extract {
    pub staging: TemporaryDirectory,
    pub relative: PathBuf,
    pub kind: ArchiveKind,
    pub single_name: String,
}

#[derive(Component)]
pub struct ExtractOutcome(pub Result<(), String>);

fn submit_extract(
    pending: Query<PendingJobData<Extract>, PendingJobFilter<ExtractOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Extract>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Process, move |cancel| {
            let result = if cancel.is_canceled() {
                Err("package archive extraction canceled".into())
            } else {
                job.kind
                    .extract(
                        &job.staging.path.join(job.relative),
                        &job.staging.path.join("package"),
                        &job.single_name,
                    )
                    .map_err(|error| error.to_string())
            };
            ExtractOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<Extract>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable, on_insert = wake_request)]
pub struct MakeExecutable {
    pub staging: TemporaryDirectory,
    pub relative: PathBuf,
}

#[derive(Component)]
pub struct MakeExecutableOutcome(pub Result<(), String>);

fn submit_make_executable(
    pending: Query<PendingJobData<MakeExecutable>, PendingJobFilter<MakeExecutableOutcome>>,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<MakeExecutable>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = (|| {
                if cancel.is_canceled() {
                    return Err("package executable preparation canceled".into());
                }
                let package_root = job.staging.path.join("package");
                let scoped = vmux_path::ScopedPath::resolve(&package_root, &job.relative)
                    .map_err(|_| "package executable escapes staging".to_string())?;
                let path = scoped
                    .as_path()
                    .canonicalize()
                    .map_err(|error| error.to_string())?;
                let canonical_root = package_root
                    .canonicalize()
                    .map_err(|error| error.to_string())?;
                if !path.starts_with(canonical_root) {
                    return Err("package executable escapes staging".into());
                }
                let metadata = std::fs::metadata(&path).map_err(|error| error.to_string())?;
                if !metadata.is_file() {
                    return Err(format!(
                        "package executable is not a regular file: {}",
                        path.display()
                    ));
                }
                let _ = ExecutableMarked::try_from((path.as_path(), &metadata))?;
                Ok(())
            })();
            MakeExecutableOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<MakeExecutable>()
                .try_insert(OperationState::Running);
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
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<WriteReceipt>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = if cancel.is_canceled() {
                Err("package receipt write canceled".into())
            } else {
                let _staging = job.staging;
                std::fs::create_dir_all(&job.directory)
                    .map_err(|error| error.to_string())
                    .and_then(|()| {
                        ReceiptFile::in_dir(&job.directory)
                            .write(&job.receipt)
                            .map_err(|error| error.to_string())
                    })
            };
            WriteReceiptOutcome(result)
        }) {
            commands
                .entity(entity)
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
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Link>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let result = if cancel.is_canceled() {
                Err("package bin linking canceled".into())
            } else {
                job.store
                    .link_bin(&job.package, &job.file, &job.name)
                    .map_err(|error| error.to_string())
            };
            LinkOutcome(result)
        }) {
            commands
                .entity(entity)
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
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Remove>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Long, move |cancel| {
            let result = if cancel.is_canceled() {
                Err("package removal canceled".into())
            } else {
                job.store
                    .remove_package_dir(&job.name)
                    .map_err(|error| error.to_string())
            };
            RemoveOutcome(result)
        }) {
            commands
                .entity(entity)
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
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state, policy, admitted) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Unlink>();
            continue;
        }
        if policy == Some(&OperationPolicy::SerializePerTarget) && !admitted {
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            let resolve_target = |path: &Path| {
                let Some(parent) = path.parent() else {
                    return path.to_path_buf();
                };
                let parent = vmux_path::PathIdentity::resolve(parent)
                    .as_path()
                    .to_path_buf();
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
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                    Err(error) => return Err(error.to_string()),
                };
                if metadata.file_type().is_symlink() {
                    let target =
                        std::fs::read_link(&job.path).map_err(|error| error.to_string())?;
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
                match std::fs::remove_file(job.path) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(error) => Err(error.to_string()),
                }
            })();
            UnlinkOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<Unlink>()
                .try_insert(OperationState::Running);
        }
    }
}
