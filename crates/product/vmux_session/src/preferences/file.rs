use std::collections::BTreeMap;
use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde::de::DeserializeOwned;
use vmux_ecs::time::Clock;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskRunning, WorkerTaskSpawned,
};
use vmux_path::{
    AtomicEncoded, BoundedRegular, DirectoryTreeCreated, EntryRenamed, FileCodecError, FileLock,
};

use super::codec::{
    SectionUpdate, StoredMode, StoredModel, StoredOnboarding, StoredSessionPreferences,
};
use super::{Content, FilePath, Kind};

const LEGACY_MODELS_FILE: &str = "agent-models.json";
const LEGACY_MODES_FILE: &str = "agent-modes.json";
const LEGACY_ONBOARDING_FILE: &str = "onboarding.json";

#[derive(Clone)]
pub(crate) struct FileJob {
    path: PathBuf,
    kind: Kind,
    update: Option<SectionUpdate>,
}

impl FileJob {
    const LOCK_TIMEOUT: Duration = Duration::from_secs(2);
    #[cfg(any(feature = "app", test))]
    const INTERACTIVE_LOCK_TIMEOUT: Duration = Duration::from_millis(50);
    const ONBOARDING_MAX_BYTES: u64 = 256 * 1024;
}

impl From<(&FilePath, Kind)> for FileJob {
    fn from((path, kind): (&FilePath, Kind)) -> Self {
        Self {
            path: path.0.clone(),
            kind,
            update: None,
        }
    }
}

impl From<(&FilePath, Kind, SectionUpdate)> for FileJob {
    fn from((path, kind, update): (&FilePath, Kind, SectionUpdate)) -> Self {
        Self {
            path: path.0.clone(),
            kind,
            update: Some(update),
        }
    }
}

impl TryFrom<(&FileJob, Instant)> for Content {
    type Error = String;

    fn try_from((job, deadline): (&FileJob, Instant)) -> Result<Self, Self::Error> {
        Self::try_from((job, deadline, &vmux_job::CancelToken::default()))
    }
}

impl TryFrom<(&FileJob, Instant, &vmux_job::CancelToken)> for Content {
    type Error = String;

    fn try_from(
        (job, deadline, cancel): (&FileJob, Instant, &vmux_job::CancelToken),
    ) -> Result<Self, Self::Error> {
        if bool::from(&cancel) {
            return Err("preference IO canceled before dispatch".to_string());
        }
        let _guard = PreferenceLock::try_from(PreferenceLockRequest {
            path: &job.path,
            deadline: deadline.min(&Clock::default() + FileJob::LOCK_TIMEOUT),
            cancel,
        })?;
        if bool::from(&cancel) {
            return Err("preference IO canceled before file access".to_string());
        }
        if let Some(update) = &job.update {
            let (mut store, complete) =
                <(StoredSessionPreferences, bool)>::try_from(PreferenceMigration {
                    canonical: job.path.clone(),
                    strict_kind: Some(job.kind),
                })?;
            if !complete {
                return Err(
                    "cannot write session preferences while legacy migration is unresolved".into(),
                );
            }
            match update {
                SectionUpdate::Models(models) => store.models = models.clone(),
                SectionUpdate::Modes(modes) => store.modes = modes.clone(),
            }
            AtomicEncoded::try_from((
                job.path.as_path(),
                &store,
                |store: &StoredSessionPreferences| Vec::<u8>::try_from(store),
            ))
            .map(|_| ())
            .map_err(|error| error.to_string())?;
            return Ok(Self::Written);
        }
        let (store, _) = <(StoredSessionPreferences, bool)>::try_from(PreferenceMigration {
            canonical: job.path.clone(),
            strict_kind: Some(job.kind),
        })?;
        Ok(Self::from((job.kind, store)))
    }
}

#[cfg(any(feature = "app", test))]
pub(crate) struct OnboardingFile<'a>(pub(crate) &'a Path);

#[cfg(any(feature = "app", test))]
impl TryFrom<OnboardingFile<'_>> for StoredOnboarding {
    type Error = String;

    fn try_from(file: OnboardingFile<'_>) -> Result<Self, Self::Error> {
        if file.0.parent().is_none() {
            return Ok(Self::default());
        }
        let cancel = vmux_job::CancelToken::default();
        let _guard = PreferenceLock::try_from(PreferenceLockRequest {
            path: file.0,
            deadline: &Clock::default() + FileJob::INTERACTIVE_LOCK_TIMEOUT,
            cancel: &cancel,
        })?;
        let (store, _) = <(StoredSessionPreferences, bool)>::try_from(PreferenceMigration {
            canonical: file.0.to_path_buf(),
            strict_kind: None,
        })?;
        Ok(store.onboarding)
    }
}

#[cfg(any(feature = "app", test))]
pub(crate) struct OnboardingSave<'a> {
    pub(crate) path: &'a Path,
    pub(crate) onboarding: &'a StoredOnboarding,
}

#[cfg(any(feature = "app", test))]
impl TryFrom<OnboardingSave<'_>> for () {
    type Error = String;

    fn try_from(save: OnboardingSave<'_>) -> Result<Self, Self::Error> {
        if save.path.parent().is_none() {
            return Err("session preferences file has no parent".into());
        }
        let cancel = vmux_job::CancelToken::default();
        let _guard = PreferenceLock::try_from(PreferenceLockRequest {
            path: save.path,
            deadline: &Clock::default() + FileJob::INTERACTIVE_LOCK_TIMEOUT,
            cancel: &cancel,
        })?;
        let (mut store, complete) =
            <(StoredSessionPreferences, bool)>::try_from(PreferenceMigration {
                canonical: save.path.to_path_buf(),
                strict_kind: None,
            })?;
        if !complete {
            return Err(
                "cannot save onboarding while legacy session preferences migration is unresolved"
                    .into(),
            );
        }
        store.onboarding = save.onboarding.clone();
        AtomicEncoded::try_from((save.path, &store, |store: &StoredSessionPreferences| {
            Vec::<u8>::try_from(store)
        }))
        .map(|_| ())
        .map_err(|error| error.to_string())
    }
}

pub(super) struct PreferenceIoPlugin;

impl Plugin for PreferenceIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WorkerTaskPlugin::<PreferenceIoOutcome>::default())
            .add_systems(Update, submit_preference_io.in_set(JobSet::Submit));
    }
}

#[derive(Component, Clone)]
pub(super) struct PendingPreferenceIo {
    pub(super) job: FileJob,
}

#[derive(Component)]
pub(super) struct PreferenceIoOutcome(pub(super) Option<Result<Content, String>>);

fn submit_preference_io(
    pending: Populated<
        (Entity, &PendingPreferenceIo, &OperationState),
        (
            With<Operation>,
            Without<WorkerTaskRunning<PreferenceIoOutcome>>,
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
        let job = request.job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: vmux_job::CancelToken| {
                PreferenceIoOutcome(Some(Content::try_from((
                    &job,
                    &Clock::default() + FileJob::LOCK_TIMEOUT,
                    &cancel,
                ))))
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingPreferenceIo>()
                .try_insert(OperationState::Running);
        }
    }
}

struct PreferenceLockRequest<'a> {
    path: &'a Path,
    deadline: Instant,
    cancel: &'a vmux_job::CancelToken,
}

struct PreferenceLock {
    _lock: File,
}

impl TryFrom<PreferenceLockRequest<'_>> for PreferenceLock {
    type Error = String;

    fn try_from(request: PreferenceLockRequest<'_>) -> Result<Self, Self::Error> {
        let parent = request
            .path
            .parent()
            .ok_or("preference file has no parent")?;
        DirectoryTreeCreated::try_from(parent).map_err(|error| error.to_string())?;
        let name = request
            .path
            .file_name()
            .ok_or("preference file has no name")?
            .to_string_lossy();
        let lock_path = parent.join(format!(".{name}.lock"));
        let lock = FileLock::try_from(lock_path.as_ref())
            .map(|lock| lock.0)
            .map_err(|error| error.to_string())?;
        let clock = Clock::default();
        loop {
            if bool::from(&request.cancel) {
                return Err("preference IO canceled while waiting for the file lock".to_string());
            }
            if Instant::from(&*clock) >= request.deadline {
                return Err("preference file lock timed out".to_string());
            }
            match lock.try_lock() {
                Ok(()) => return Ok(Self { _lock: lock }),
                Err(TryLockError::Error(error)) => return Err(error.to_string()),
                Err(TryLockError::WouldBlock) => {}
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
}

struct LegacySection<'a> {
    path: &'a Path,
    max_bytes: u64,
    strict: bool,
}

struct LegacyValue<T>(Option<Option<T>>);

impl<T: DeserializeOwned> TryFrom<LegacySection<'_>> for LegacyValue<T> {
    type Error = String;

    fn try_from(section: LegacySection<'_>) -> Result<Self, Self::Error> {
        match Option::<Vec<u8>>::try_from(BoundedRegular(section.path, section.max_bytes))
            .map_err(FileCodecError::Io)
            .and_then(|opt| {
                opt.map(|bytes| {
                    let bytes: &[u8] = &bytes;
                    ({ serde_json::from_slice::<T>(bytes) }).map_err(FileCodecError::Decode)
                })
                .transpose()
            }) {
            Ok(Some(value)) => Ok(Self(Some(Some(value)))),
            Ok(None) => Ok(Self(None)),
            Err(error) => {
                if section.strict {
                    return Err(error.to_string());
                }
                let action = match error {
                    FileCodecError::Io(_) => "read",
                    FileCodecError::Encode(_) | FileCodecError::Decode(_) => "migrate",
                };
                tracing::warn!(
                    "failed to {action} {}: {error}; leaving untouched",
                    section.path.display()
                );
                Ok(Self(Some(None)))
            }
        }
    }
}

struct PreferenceMigration {
    canonical: PathBuf,
    strict_kind: Option<Kind>,
}

impl TryFrom<PreferenceMigration> for (StoredSessionPreferences, bool) {
    type Error = String;

    fn try_from(migration: PreferenceMigration) -> Result<Self, Self::Error> {
        if let Some(store) = Option::<Vec<u8>>::try_from(BoundedRegular(
            migration.canonical.as_ref(),
            Content::MAX_BYTES as u64,
        ))
        .map_err(FileCodecError::Io)
        .and_then(|opt| {
            opt.map(|bytes| {
                let bytes: &[u8] = &bytes;
                (StoredSessionPreferences::try_from(bytes)).map_err(FileCodecError::Decode)
            })
            .transpose()
        })
        .map_err(|error| error.to_string())?
        {
            return Ok((store, true));
        }
        let Some(parent) = migration.canonical.parent().map(Path::to_path_buf) else {
            return Ok((StoredSessionPreferences::default(), true));
        };
        let models_path = parent.join(LEGACY_MODELS_FILE);
        let modes_path = parent.join(LEGACY_MODES_FILE);
        let onboarding_path = parent.join(LEGACY_ONBOARDING_FILE);
        let models = LegacyValue::<BTreeMap<String, StoredModel>>::try_from(LegacySection {
            path: &models_path,
            max_bytes: Content::MAX_BYTES as u64,
            strict: migration.strict_kind == Some(Kind::Models),
        })?
        .0;
        let modes = LegacyValue::<BTreeMap<String, StoredMode>>::try_from(LegacySection {
            path: &modes_path,
            max_bytes: Content::MAX_BYTES as u64,
            strict: migration.strict_kind == Some(Kind::Modes),
        })?
        .0;
        let onboarding = LegacyValue::<StoredOnboarding>::try_from(LegacySection {
            path: &onboarding_path,
            max_bytes: FileJob::ONBOARDING_MAX_BYTES,
            strict: false,
        })?
        .0;
        if models.is_none() && modes.is_none() && onboarding.is_none() {
            return Ok((StoredSessionPreferences::default(), true));
        }
        let mut store = StoredSessionPreferences::default();
        let mut migrated_paths = Vec::new();
        let mut complete = true;
        match models {
            Some(Some(value)) => {
                store.models = value;
                migrated_paths.push(models_path);
            }
            Some(None) => complete = false,
            None => {}
        }
        match modes {
            Some(Some(value)) => {
                store.modes = value;
                migrated_paths.push(modes_path);
            }
            Some(None) => complete = false,
            None => {}
        }
        match onboarding {
            Some(Some(mut value)) => {
                if value.schema != 2 {
                    value.schema = 2;
                    value.session_id.clear();
                }
                store.onboarding = value;
                migrated_paths.push(onboarding_path);
            }
            Some(None) => complete = false,
            None => {}
        }
        if complete && !migrated_paths.is_empty() {
            AtomicEncoded::try_from((
                migration.canonical.as_path(),
                &store,
                |store: &StoredSessionPreferences| Vec::<u8>::try_from(store),
            ))
            .map(|_| ())
            .map_err(|error| error.to_string())?;
            for legacy in migrated_paths {
                let mut backup = legacy.as_os_str().to_os_string();
                backup.push(".migrated");
                let _ = EntryRenamed::try_from((legacy.as_path(), Path::new(&backup)));
            }
        }
        Ok((store, complete))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn onboarding_file_read_bounded_rejects_fifo_symlink_and_oversized_files() {
        let dir = vmux_test::TempDir::new("vmux-session-pref-file").unwrap();
        let regular = dir.path().join("session-preferences.ron");
        fs::write(&regular, b"(version: 1)\n").unwrap();
        assert_eq!(
            Vec::<u8>::try_from(BoundedRegular(
                regular.as_ref(),
                FileJob::ONBOARDING_MAX_BYTES
            ))
            .unwrap(),
            b"(version: 1)\n"
        );

        let link = dir.path().join("link.ron");
        symlink(&regular, &link).unwrap();
        assert!(
            Vec::<u8>::try_from(BoundedRegular(link.as_ref(), FileJob::ONBOARDING_MAX_BYTES))
                .is_err()
        );

        let fifo = dir.path().join("pipe.ron");
        let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(
            Vec::<u8>::try_from(BoundedRegular(fifo.as_ref(), FileJob::ONBOARDING_MAX_BYTES))
                .is_err()
        );

        let oversized = dir.path().join("huge.ron");
        fs::write(
            &oversized,
            vec![b'a'; FileJob::ONBOARDING_MAX_BYTES as usize + 1],
        )
        .unwrap();
        assert!(
            Vec::<u8>::try_from(BoundedRegular(
                oversized.as_ref(),
                FileJob::ONBOARDING_MAX_BYTES
            ))
            .is_err()
        );
    }
}
