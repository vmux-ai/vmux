use std::fs;
use std::path::PathBuf;
use std::task::Waker;
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::{JobWake, Operation, OperationPolicy, OperationState};
use vmux_job::{CancelToken, JobSet, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskSpawned};
use vmux_path::ScopedPath;

use crate::platform::installer::ExecutableMarked;
use crate::storage::installer::archive::{ArchiveExtracted, ArchiveKind, ExtractArchiveRequest};
use crate::storage::installer::download::{
    ArtifactDownloadRequest, ArtifactDownloaded, PACKAGE_MAX_BYTES, RemoteArtifact,
};
use crate::storage::installer::temporary::TemporaryDirectory;
use crate::storage::installer::{PendingJobData, PendingJobFilter};

pub(super) struct StageIoPlugin;

impl Plugin for StageIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<PrepareOutcome>::default(),
            WorkerTaskPlugin::<DownloadOutcome>::default(),
            WorkerTaskPlugin::<ExtractOutcome>::default(),
            WorkerTaskPlugin::<MakeExecutableOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_prepare,
                submit_download,
                submit_extract,
                submit_make_executable,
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
pub struct Prepare {
    pub staging: TemporaryDirectory,
}

#[derive(Component)]
pub struct PrepareOutcome(pub Result<(), String>);

fn submit_prepare(
    pending: Query<PendingJobData<Prepare>, PendingJobFilter<PrepareOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for item in &pending {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) {
            commands.entity(item.entity).try_remove::<Prepare>();
            continue;
        }
        if item.policy == Some(&OperationPolicy::SerializePerTarget) && !item.admitted {
            continue;
        }
        let staging = item.job.staging.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            item.entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = if bool::from(&cancel) {
                    Err("package preparation canceled".into())
                } else {
                    fs::create_dir_all(staging.path.join("package"))
                        .map_err(|error| error.to_string())
                };
                PrepareOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(item.entity)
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
    pub progress: ChannelSender<Transferred>,
    pub wake: Option<Waker>,
}

#[derive(Component)]
pub struct DownloadOutcome(pub Result<(), String>);

pub struct Transferred {
    pub bytes: u64,
    pub total: Option<u64>,
}

fn submit_download(
    pending: Query<PendingJobData<Download>, PendingJobFilter<DownloadOutcome>>,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for item in &pending {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) {
            commands.entity(item.entity).try_remove::<Download>();
            continue;
        }
        if item.policy == Some(&OperationPolicy::SerializePerTarget) && !item.admitted {
            continue;
        }
        let job = item.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            item.entity,
            Lane::Process,
            move |cancel: CancelToken| {
                let mut updated: Option<Instant> = None;
                let destination = job.staging.path.join(&job.relative);
                let result = ArtifactDownloaded::try_from(ArtifactDownloadRequest {
                    artifact: &job.artifact,
                    destination: &destination,
                    max_bytes: PACKAGE_MAX_BYTES,
                    progress: |bytes, total| {
                        if updated.is_none_or(|at| at.elapsed() >= Duration::from_millis(150))
                            || total == Some(bytes)
                        {
                            let _ = job.progress.send(Transferred { bytes, total });
                            if let Some(wake) = &job.wake {
                                wake.wake_by_ref();
                            }
                            updated = Some(Instant::now());
                        }
                    },
                    is_canceled: {
                        let cancel = cancel.clone();
                        move || bool::from(&cancel)
                    },
                })
                .map(|_| ())
                .map_err(|error| error.to_string());
                DownloadOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(item.entity)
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
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for item in &pending {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) {
            commands.entity(item.entity).try_remove::<Extract>();
            continue;
        }
        if item.policy == Some(&OperationPolicy::SerializePerTarget) && !item.admitted {
            continue;
        }
        let job = item.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            item.entity,
            Lane::Process,
            move |cancel: CancelToken| {
                let result = if bool::from(&cancel) {
                    Err("package archive extraction canceled".into())
                } else {
                    let archive_file = job.staging.path.join(&job.relative);
                    let package_dir = job.staging.path.join("package");
                    ArchiveExtracted::try_from(ExtractArchiveRequest {
                        kind: job.kind,
                        file: &archive_file,
                        destination: &package_dir,
                        single_name: &job.single_name,
                    })
                    .map(|_| ())
                    .map_err(|error| error.to_string())
                };
                ExtractOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(item.entity)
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
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for item in &pending {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) {
            commands.entity(item.entity).try_remove::<MakeExecutable>();
            continue;
        }
        if item.policy == Some(&OperationPolicy::SerializePerTarget) && !item.admitted {
            continue;
        }
        let job = item.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            item.entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let result = (|| {
                    if bool::from(&cancel) {
                        return Err("package executable preparation canceled".into());
                    }
                    let package_root = job.staging.path.join("package");
                    let scoped =
                        ScopedPath::try_from((package_root.as_ref(), job.relative.as_ref()))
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
                    let metadata = fs::metadata(&path).map_err(|error| error.to_string())?;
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
            },
        ))
        .0
        {
            commands
                .entity(item.entity)
                .try_remove::<MakeExecutable>()
                .try_insert(OperationState::Running);
        }
    }
}
