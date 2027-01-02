use std::fs::TryLockError;
use std::hash::{DefaultHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::Clock;
use vmux_ecs::{EntityTarget, Operation, OperationBundle, OperationState};
use vmux_git::worktree::CheckoutInfo;
use vmux_job::{
    CancelToken, JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskRunning,
    WorkerTaskSpawned,
};
use vmux_path::{AtomicPublication, BoundedRegular, CanonicalPath, EntryRenamed, FileLock};

use super::{File, Loaded, Reconcile};
use crate::approval::codec::{Codec, Content, LegacyJson};

pub(super) struct ApprovalJobsPlugin;

impl Plugin for ApprovalJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<FileIoOutcome>::default(),
            WorkerTaskPlugin::<ScopeResolveOutcome>::default(),
        ))
        .add_systems(
            Update,
            (submit_file_io, submit_scope_resolve).in_set(JobSet::Submit),
        );
    }
}

#[derive(Component, Clone)]
pub(super) struct PendingFileIo(pub(super) FileJob);

#[derive(Component)]
pub(super) struct FileIoOutcome(pub(super) Option<Result<Content, String>>);

#[derive(Component, Clone)]
pub(super) struct PendingScopeResolve(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct ScopeResolveOutcome(pub(super) Option<Result<ResolvedScope, String>>);

pub(super) struct ResolvedScope {
    pub(super) repository: Option<PathBuf>,
    pub(super) directory: Option<PathBuf>,
}

fn submit_file_io(
    pending: Populated<
        (Entity, &PendingFileIo, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<FileIoOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = request.0.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                FileIoOutcome(Some(Content::try_from((
                    &job,
                    Instant::from(&Clock::default()) + Duration::from_secs(2),
                    &cancel,
                ))))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingFileIo>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_scope_resolve(
    pending: Populated<
        (Entity, &PendingScopeResolve, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<ScopeResolveOutcome>>,
        ),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = ScopeJob(request.0.clone());
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                ScopeResolveOutcome(Some(ResolvedScope::try_from((&job, &cancel))))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingScopeResolve>()
                .try_insert(OperationState::Running);
        }
    }
}

#[derive(Clone)]
pub(crate) struct FileJob {
    path: PathBuf,
    bytes: Option<Arc<[u8]>>,
    expected: Option<u64>,
}

impl From<PathBuf> for FileJob {
    fn from(path: PathBuf) -> Self {
        Self {
            path,
            bytes: None,
            expected: None,
        }
    }
}

impl From<(PathBuf, Vec<u8>, Option<u64>)> for FileJob {
    fn from((path, bytes, expected): (PathBuf, Vec<u8>, Option<u64>)) -> Self {
        Self {
            path,
            bytes: Some(bytes.into()),
            expected,
        }
    }
}

impl TryFrom<(&FileJob, Instant, &CancelToken)> for Content {
    type Error = String;

    fn try_from(
        (job, deadline, cancel): (&FileJob, Instant, &CancelToken),
    ) -> Result<Self, String> {
        if bool::from(&cancel) {
            return Err("approval IO canceled before dispatch".into());
        }
        let parent = job.path.parent().ok_or("approval file has no parent")?;
        let name = job
            .path
            .file_name()
            .ok_or("approval file has no name")?
            .to_string_lossy();
        let lock = FileLock::try_from((parent.join(format!(".{name}.lock"))).as_ref())
            .map(|lock| lock.0)
            .map_err(|e| e.to_string())?;
        let deadline = deadline.min(Instant::from(&Clock::default()) + Duration::from_secs(2));
        loop {
            if bool::from(&cancel) {
                return Err("approval lock canceled".into());
            }
            if Instant::from(&Clock::default()) >= deadline {
                return Err("approval file lock timed out".into());
            }
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(10)),
                Err(TryLockError::Error(error)) => return Err(error.to_string()),
            }
        }
        if bool::from(&cancel) {
            return Err("approval IO canceled before file access".into());
        }
        let fingerprint = |bytes: &[u8]| {
            let mut hash = DefaultHasher::new();
            hash.write(bytes);
            hash.finish()
        };
        let original =
            Option::<Vec<u8>>::try_from(BoundedRegular(job.path.as_ref(), Codec::LIMIT as u64))
                .map_err(|e| e.to_string())?;
        let current_fingerprint = original.as_deref().map(fingerprint);
        if let Some(bytes) = &job.bytes {
            if current_fingerprint != job.expected {
                return Err("approval file changed before replacement write".into());
            }
            AtomicPublication::from((job.path.as_ref(), bytes.as_ref()))
                .result
                .map_err(|e| e.to_string())?;
            return Ok(Content::Written(fingerprint(bytes)));
        }
        let (records, current_fingerprint) = match original {
            Some(bytes) => (
                Vec::from(Codec::try_from(bytes.as_slice())?),
                current_fingerprint,
            ),
            None => {
                if job.path.extension().and_then(|ext| ext.to_str()) == Some("ron") {
                    let legacy = job.path.with_extension("json");
                    match Option::<Vec<u8>>::try_from(BoundedRegular(
                        legacy.as_ref(),
                        Codec::LIMIT as u64,
                    ))
                    .map_err(|e| e.to_string())?
                    {
                        Some(bytes) => {
                            match <(Vec<(String, String, String)>, Vec<u8>)>::try_from(LegacyJson(
                                &bytes,
                            )) {
                                Ok((records, encoded)) => {
                                    AtomicPublication::from((job.path.as_ref(), encoded.as_ref()))
                                        .result
                                        .map_err(|e| e.to_string())?;
                                    let mut backup = legacy.as_os_str().to_os_string();
                                    backup.push(".migrated");
                                    let _ = EntryRenamed::try_from((
                                        legacy.as_path(),
                                        Path::new(&backup),
                                    ));
                                    (records, Some(fingerprint(&encoded)))
                                }
                                Err(_) => {
                                    tracing::warn!(
                                        "failed to migrate legacy approvals {}; leaving legacy file untouched",
                                        legacy.display()
                                    );
                                    Default::default()
                                }
                            }
                        }
                        None => Default::default(),
                    }
                } else {
                    Default::default()
                }
            }
        };
        Ok(Content::Read {
            records,
            fingerprint: current_fingerprint,
        })
    }
}

#[derive(Clone)]
pub(crate) struct ScopeJob(pub(crate) PathBuf);

impl TryFrom<(&ScopeJob, &CancelToken)> for ResolvedScope {
    type Error = String;

    fn try_from((job, cancel): (&ScopeJob, &CancelToken)) -> Result<Self, String> {
        if bool::from(&cancel) {
            return Err("approval scope resolution canceled".into());
        }
        let repository = CheckoutInfo::try_from(job.0.as_path())
            .ok()
            .map(|checkout| checkout.common_dir);
        let directory = CanonicalPath::try_from(job.0.as_path())
            .ok()
            .map(|canonical| canonical.0);
        Ok(Self {
            repository,
            directory,
        })
    }
}

pub(super) struct FlushRead {
    pub(super) file: Entity,
    pub(super) path: PathBuf,
    pub(super) deadline: Instant,
}

impl Command for FlushRead {
    type Out = Result<(), io::Error>;

    fn apply(self, world: &mut World) -> Result<(), io::Error> {
        let Self {
            file,
            path,
            deadline,
        } = self;
        let bundle = OperationBundle::try_new("approval.exit-read")
            .map_err(|error| io::Error::other(error.to_string()))?
            .running();
        let operation = world.spawn((bundle, EntityTarget::<File>::new(file))).id();
        let Some(mut state) = world.get_mut::<File>(file) else {
            world.despawn(operation);
            return Err(io::Error::other("approval file entity missing"));
        };
        state.read = Some(operation);
        match Content::try_from((&FileJob::from(path), deadline, &CancelToken::default())) {
            Ok(Content::Read {
                records,
                fingerprint,
            }) => {
                world.write_message(Loaded {
                    file,
                    operation,
                    fingerprint,
                    result: Ok(records),
                });
                world.run_schedule(Reconcile);
                world.despawn(operation);
                Ok(())
            }
            Err(error) => {
                world.write_message(Loaded {
                    file,
                    operation,
                    fingerprint: None,
                    result: Err(error.clone()),
                });
                world.run_schedule(Reconcile);
                tracing::warn!("approval exit read failed: {error}");
                Err(io::Error::other(error))
            }
            _ => Err(io::Error::other("unexpected approval read content")),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn replacement_refuses_a_changed_file_and_preserves_the_external_update() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("approvals.ron");
        let original = b"(by_agent: {\"one\": {\"/scope\": [\"edit\"]}})\n";
        fs::write(&path, original).unwrap();
        let Content::Read { fingerprint, .. } = Content::try_from((
            &FileJob::from(path.clone()),
            Instant::now() + Duration::from_secs(2),
            &CancelToken::default(),
        ))
        .unwrap() else {
            panic!("read returned no records");
        };
        let replacement = b"(by_agent: {\"other\": {\"/scope\": [\"run\"]}})\n";
        fs::write(&path, replacement).unwrap();
        let result = Content::try_from((
            &FileJob::from((path.clone(), original.to_vec(), fingerprint)),
            Instant::now() + Duration::from_secs(2),
            &CancelToken::default(),
        ));
        assert!(result.is_err());
        assert_eq!(fs::read(path).unwrap(), replacement);
    }

    #[test]
    fn oversized_input_is_refused_before_decoding_or_replacement() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("approvals.ron");
        let source = fs::File::create(&path).unwrap();
        source.set_len(16 * 1024 * 1024 + 1).unwrap();
        assert!(
            Content::try_from((
                &FileJob::from(path.clone()),
                Instant::now() + Duration::from_secs(2),
                &CancelToken::default(),
            ))
            .is_err()
        );
        assert_eq!(fs::metadata(path).unwrap().len(), 16 * 1024 * 1024 + 1);
    }

    #[test]
    fn a_held_lock_obeys_the_supplied_deadline_without_changing_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("approvals.ron");
        let original = b"(by_agent: {})\n";
        fs::write(&path, original).unwrap();
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.path().join(".approvals.ron.lock"))
            .unwrap();
        lock.lock().unwrap();
        let start = Instant::now();
        assert!(
            Content::try_from((
                &FileJob::from(path.clone()),
                start + Duration::from_millis(40),
                &CancelToken::default(),
            ))
            .is_err()
        );
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(fs::read(path).unwrap(), original);
    }

    #[test]
    fn legacy_json_approvals_migrate_to_ron_with_backup() {
        let directory = tempfile::tempdir().unwrap();
        let legacy = directory.path().join("agent-approvals.json");
        let canonical = directory.path().join("agent-approvals.ron");
        fs::write(&legacy, br#"{"by_agent":{"one":{"/scope":["edit"]}}}"#).unwrap();
        let Content::Read {
            records,
            fingerprint,
        } = Content::try_from((
            &FileJob::from(canonical.clone()),
            Instant::now() + Duration::from_secs(2),
            &CancelToken::default(),
        ))
        .unwrap()
        else {
            panic!("expected read result");
        };
        assert_eq!(
            records,
            vec![("one".into(), "/scope".into(), "edit".into())]
        );
        assert!(fingerprint.is_some());
        assert!(canonical.is_file());
        assert!(!legacy.exists());
        assert!(
            directory
                .path()
                .join("agent-approvals.json.migrated")
                .is_file()
        );
    }
}
