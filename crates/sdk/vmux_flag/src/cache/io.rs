use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
#[cfg(all(test, feature = "http"))]
use std::sync::MutexGuard;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use bevy_app::{App, PostUpdate, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use sha2::{Digest, Sha256};
use uuid::Uuid;
use vmux_ecs::{JobWake, Operation, OperationState};
use vmux_job::{
    JobSet, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskRunning, WorkerTaskSpawned,
};
use vmux_path::{
    BoundedRegular, CreatedNewFile, DirectoryEntries, DirectorySynced, EntryRenamed,
    ExclusiveFileLock, FileLock, FileRemoved, RegularFileSynced,
};

pub(super) struct CacheIoPlugin;

impl bevy_app::Plugin for CacheIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<OpenOutcome>::default(),
            WorkerTaskPlugin::<WriteOutcome>::default(),
            WorkerTaskPlugin::<ConfirmOutcome>::default(),
            WorkerTaskPlugin::<CleanupOutcome>::default(),
        ))
        .add_systems(
            Update,
            (submit_open, submit_write, submit_confirm, submit_cleanup).in_set(JobSet::Submit),
        )
        .add_systems(
            PostUpdate,
            (
                cleanup_request::<Open>,
                cleanup_request::<Write>,
                cleanup_request::<Confirm>,
                cleanup_request::<Cleanup>,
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

#[derive(Component)]
#[component(immutable)]
pub(super) struct SubmittedOwner(pub(super) Option<Entity>);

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

pub(super) struct Writer {
    pub(super) path: PathBuf,
    lock: Mutex<File>,
}

#[cfg(all(test, feature = "http"))]
impl Writer {
    pub(super) fn pause(&self) -> MutexGuard<'_, File> {
        self.lock.lock().unwrap()
    }
}

#[derive(Clone, Component)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Open {
    pub(super) path: PathBuf,
}

pub(super) struct Opened {
    pub(super) writer: Arc<Writer>,
    pub(super) bytes: Option<Vec<u8>>,
}

#[derive(Component)]
pub(super) struct OpenOutcome(pub(super) Option<Result<Opened, String>>);

fn submit_open(
    pending: Query<
        (
            Entity,
            &Open,
            Option<&ChildOf>,
            &OperationState,
            Option<&SubmittedOwner>,
        ),
        (
            With<Operation>,
            Without<WorkerTaskRunning<OpenOutcome>>,
            Without<OpenOutcome>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Open>();
            continue;
        }
        let current_owner = parent.map(ChildOf::parent);
        if owner.is_some_and(|owner| owner.0 != current_owner) {
            continue;
        }
        let path = job.path.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let result = (|| -> io::Result<Opened> {
                    let parent = path
                        .parent()
                        .ok_or_else(|| io::Error::other("feature cache needs a parent"))?;
                    let lock = FileLock::try_from((path.with_extension("lock")).as_ref())
                        .map(|lock| lock.0)?;
                    ExclusiveFileLock::try_from(&lock)
                        .map(|_| ())
                        .map_err(|error| io::Error::other(error.to_string()))?;
                    let stem = path
                        .file_stem()
                        .and_then(|name| name.to_str())
                        .ok_or_else(|| io::Error::other("feature cache needs a file name"))?;
                    let prefix = format!("{stem}.");
                    let mut removed = false;
                    for entry in DirectoryEntries::try_from(parent)?.0 {
                        let entry = entry?;
                        let name = entry.file_name();
                        let Some(name) = name.to_str() else { continue };
                        let Some(identifier) = name
                            .strip_prefix(&prefix)
                            .and_then(|name| name.strip_suffix(".tmp"))
                        else {
                            continue;
                        };
                        let Ok(operation) = Uuid::parse_str(identifier) else {
                            continue;
                        };
                        if operation.to_string() != identifier || !entry.file_type()?.is_file() {
                            continue;
                        }
                        FileRemoved::try_from(entry.path().as_path())?;
                        removed = true;
                    }
                    if removed {
                        DirectorySynced::try_from(parent).map(|_| ())?;
                    }
                    let bytes = Option::<Vec<u8>>::try_from(BoundedRegular(
                        path.as_ref(),
                        16 * 1024 * 1024,
                    ))?;
                    if bytes.is_some() {
                        RegularFileSynced::try_from(path.as_ref()).map(|_| ())?;
                    }
                    Ok(Opened {
                        writer: Arc::new(Writer {
                            path,
                            lock: Mutex::new(lock),
                        }),
                        bytes,
                    })
                })()
                .map_err(|error| error.to_string());
                OpenOutcome(Some(result))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Open>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

#[derive(Clone, Component)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Write {
    pub(super) writer: Arc<Writer>,
    pub(super) operation: Uuid,
    pub(super) bytes: Arc<[u8]>,
    pub(super) permit: Option<Arc<AtomicBool>>,
    #[cfg(test)]
    pub(super) fail_directory_sync: bool,
    #[cfg(test)]
    pub(super) fail_before_replacement: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    NotInstalled,
    Replaced,
    Durable,
}

pub(super) struct Written {
    pub(super) stage: Stage,
    pub(super) temporary: Option<PathBuf>,
    pub(super) error: Option<String>,
}

#[derive(Component)]
pub(super) struct WriteOutcome(pub(super) Option<Written>);

fn submit_write(
    pending: Query<
        (
            Entity,
            &Write,
            Option<&ChildOf>,
            &OperationState,
            Option<&SubmittedOwner>,
        ),
        (
            With<Operation>,
            Without<WorkerTaskRunning<WriteOutcome>>,
            Without<WriteOutcome>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Write>();
            continue;
        }
        let current_owner = parent.map(ChildOf::parent);
        if owner.is_some_and(|owner| owner.0 != current_owner) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let mut stage = Stage::NotInstalled;
                let mut created = false;
                let result = (|| -> io::Result<()> {
                    if job.bytes.len() > 16 * 1024 * 1024 {
                        return Err(io::Error::other("feature cache exceeds 16 MiB"));
                    }
                    let _owner = job
                        .writer
                        .lock
                        .lock()
                        .map_err(|_| io::Error::other("feature writer lock is poisoned"))?;
                    let temporary = job
                        .writer
                        .path
                        .with_extension(format!("{}.tmp", job.operation));
                    let mut file = CreatedNewFile::try_from(temporary.as_path())?.0;
                    created = true;
                    file.write_all(&job.bytes)?;
                    file.sync_all()?;
                    drop(file);
                    if job
                        .permit
                        .as_ref()
                        .is_some_and(|permit| !permit.load(Ordering::Acquire))
                    {
                        return Err(io::Error::other("feature cache transaction was canceled"));
                    }
                    #[cfg(test)]
                    if job.fail_before_replacement {
                        return Err(io::Error::other("injected pre-replacement failure"));
                    }
                    EntryRenamed::try_from((temporary.as_path(), job.writer.path.as_path()))?;
                    stage = Stage::Replaced;
                    #[cfg(test)]
                    if job.fail_directory_sync {
                        return Err(io::Error::other("injected directory sync failure"));
                    }
                    DirectorySynced::try_from(
                        job.writer
                            .path
                            .parent()
                            .ok_or_else(|| io::Error::other("feature cache needs a parent"))?,
                    )
                    .map(|_| ())?;
                    stage = Stage::Durable;
                    Ok(())
                })();
                WriteOutcome(Some(Written {
                    stage,
                    temporary: if created && stage == Stage::NotInstalled {
                        Some(
                            job.writer
                                .path
                                .with_extension(format!("{}.tmp", job.operation)),
                        )
                    } else {
                        None
                    },
                    error: result.err().map(|error| error.to_string()),
                }))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Write>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

#[derive(Clone, Component)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Confirm {
    pub(super) writer: Arc<Writer>,
    pub(super) fingerprint: [u8; 32],
}

#[derive(Component)]
pub(super) struct ConfirmOutcome(pub(super) Option<Result<(), String>>);

fn submit_confirm(
    pending: Query<
        (
            Entity,
            &Confirm,
            Option<&ChildOf>,
            &OperationState,
            Option<&SubmittedOwner>,
        ),
        (
            With<Operation>,
            Without<WorkerTaskRunning<ConfirmOutcome>>,
            Without<ConfirmOutcome>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Confirm>();
            continue;
        }
        let current_owner = parent.map(ChildOf::parent);
        if owner.is_some_and(|owner| owner.0 != current_owner) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let result = (|| -> io::Result<()> {
                    let _owner = job
                        .writer
                        .lock
                        .lock()
                        .map_err(|_| io::Error::other("feature writer lock is poisoned"))?;
                    let bytes = Vec::<u8>::try_from(BoundedRegular(
                        job.writer.path.as_ref(),
                        16 * 1024 * 1024,
                    ))?;
                    if <[u8; 32]>::from(Sha256::digest(&bytes)) != job.fingerprint {
                        return Err(io::Error::other(
                            "feature cache differs from its uncertain transaction",
                        ));
                    }
                    RegularFileSynced::try_from(job.writer.path.as_ref()).map(|_| ())?;
                    Ok(())
                })()
                .map_err(|error| error.to_string());
                ConfirmOutcome(Some(result))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Confirm>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

#[derive(Clone, Component)]
#[component(immutable, on_insert = wake_request)]
pub(super) struct Cleanup {
    pub(super) writer: Arc<Writer>,
    pub(super) operation: Uuid,
}

#[derive(Component)]
pub(super) struct CleanupOutcome(pub(super) Option<Result<(), String>>);

fn submit_cleanup(
    pending: Query<
        (
            Entity,
            &Cleanup,
            Option<&ChildOf>,
            &OperationState,
            Option<&SubmittedOwner>,
        ),
        (
            With<Operation>,
            Without<WorkerTaskRunning<CleanupOutcome>>,
            Without<CleanupOutcome>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state, owner) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Cleanup>();
            continue;
        }
        let current_owner = parent.map(ChildOf::parent);
        if owner.is_some_and(|owner| owner.0 != current_owner) {
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let result = (|| -> io::Result<()> {
                    let _owner = job
                        .writer
                        .lock
                        .lock()
                        .map_err(|_| io::Error::other("feature writer lock is poisoned"))?;
                    let temporary = job
                        .writer
                        .path
                        .with_extension(format!("{}.tmp", job.operation));
                    match FileRemoved::try_from(temporary.as_path()) {
                        Ok(_) => DirectorySynced::try_from(
                            job.writer.path.parent().unwrap_or(Path::new(".")),
                        )
                        .map(|_| ()),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
                        Err(error) => Err(error),
                    }
                })()
                .map_err(|error| error.to_string());
                CleanupOutcome(Some(result))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Cleanup>()
                .try_insert((OperationState::Running, SubmittedOwner(current_owner)));
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs;
    use std::thread;
    use std::time::{Duration, Instant};

    use vmux_ecs::OperationBundle;

    use super::*;

    pub(in super::super) fn run_blocking<In: Component, Out: Component>(input: In) -> Out {
        let mut app = App::new();
        app.add_plugins((vmux_job::JobsPlugin, CacheIoPlugin));
        let entity = app
            .world_mut()
            .spawn((OperationBundle::named("flags.cache.io.test"), input))
            .id();
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if let Some(outcome) = app.world_mut().entity_mut(entity).take::<Out>() {
                return outcome;
            }
            assert!(Instant::now() < until, "cache IO task did not finish");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn restart_recovers_only_regular_temporary_files_owned_by_the_selected_cache() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("flags.json");
        let orphan = directory
            .path()
            .join(format!("flags.{}.tmp", Uuid::new_v4()));
        let unrelated = directory
            .path()
            .join(format!("other.{}.tmp", Uuid::new_v4()));
        let malformed = directory.path().join("flags.unrecognized.tmp");
        for file in [&orphan, &unrelated, &malformed] {
            fs::write(file, b"preserved input").unwrap()
        }
        let opened = run_blocking::<_, OpenOutcome>(Open { path })
            .0
            .unwrap()
            .unwrap();
        assert!(opened.bytes.is_none());
        assert!(!orphan.exists());
        assert_eq!(fs::read(unrelated).unwrap(), b"preserved input");
        assert_eq!(fs::read(malformed).unwrap(), b"preserved input");
    }

    #[test]
    fn uncertain_replacement_requires_confirmation_of_the_same_candidate() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cache.json");
        fs::write(&path, b"previous").unwrap();
        let opened = run_blocking::<_, OpenOutcome>(Open { path: path.clone() })
            .0
            .unwrap()
            .unwrap();
        let operation = Uuid::new_v4();
        let candidate: Arc<[u8]> = Arc::from(&b"candidate"[..]);
        let result = run_blocking::<_, WriteOutcome>(Write {
            writer: opened.writer.clone(),
            operation,
            bytes: candidate.clone(),
            permit: None,
            fail_directory_sync: true,
            fail_before_replacement: false,
        })
        .0
        .unwrap();
        assert_eq!(result.stage, Stage::Replaced);
        assert!(result.error.is_some());
        assert_eq!(fs::read(&path).unwrap(), &*candidate);
        assert!(
            run_blocking::<_, ConfirmOutcome>(Confirm {
                writer: opened.writer.clone(),
                fingerprint: Sha256::digest(b"wrong candidate").into(),
            })
            .0
            .unwrap()
            .is_err()
        );
        run_blocking::<_, ConfirmOutcome>(Confirm {
            writer: opened.writer.clone(),
            fingerprint: Sha256::digest(&candidate).into(),
        })
        .0
        .unwrap()
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), &*candidate);
        assert!(
            !opened
                .writer
                .path
                .with_extension(format!("{operation}.tmp"))
                .exists()
        );
    }

    #[test]
    fn pre_replacement_failure_preserves_current_bytes_and_owned_cleanup_allows_retry() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("cache.json");
        fs::write(&path, b"previous").unwrap();
        let opened = run_blocking::<_, OpenOutcome>(Open { path: path.clone() })
            .0
            .unwrap()
            .unwrap();
        let operation = Uuid::new_v4();
        let candidate: Arc<[u8]> = Arc::from(&b"candidate"[..]);
        let result = run_blocking::<_, WriteOutcome>(Write {
            writer: opened.writer.clone(),
            operation,
            bytes: candidate.clone(),
            permit: None,
            fail_directory_sync: false,
            fail_before_replacement: true,
        })
        .0
        .unwrap();
        assert_eq!(result.stage, Stage::NotInstalled);
        assert_eq!(fs::read(&path).unwrap(), b"previous");
        assert_eq!(
            result.temporary.as_ref(),
            Some(
                &opened
                    .writer
                    .path
                    .with_extension(format!("{operation}.tmp"))
            )
        );
        run_blocking::<_, CleanupOutcome>(Cleanup {
            writer: opened.writer.clone(),
            operation,
        })
        .0
        .unwrap()
        .unwrap();
        assert!(
            !opened
                .writer
                .path
                .with_extension(format!("{operation}.tmp"))
                .exists()
        );
        let retried = run_blocking::<_, WriteOutcome>(Write {
            writer: opened.writer.clone(),
            operation,
            bytes: candidate.clone(),
            permit: None,
            fail_directory_sync: false,
            fail_before_replacement: false,
        })
        .0
        .unwrap();
        assert_eq!(retried.stage, Stage::Durable);
        assert_eq!(fs::read(&path).unwrap(), &*candidate);
    }
}
