use std::collections::BTreeMap;
use std::fs::TryLockError;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::Clock;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};
use vmux_path::{AtomicFile, BoundedFile, FileLock};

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

    pub(crate) fn read(path: &FilePath, kind: Kind) -> Self {
        Self {
            path: path.0.clone(),
            kind,
            update: None,
        }
    }

    pub(crate) fn write(path: &FilePath, kind: Kind, update: SectionUpdate) -> Self {
        Self {
            path: path.0.clone(),
            kind,
            update: Some(update),
        }
    }

    pub(crate) fn execute_until(&self, deadline: Instant) -> Result<Content, String> {
        self.execute_until_cancellable(deadline, &vmux_job::CancelToken::none())
    }

    pub(crate) fn execute_until_cancellable(
        &self,
        deadline: Instant,
        cancel: &vmux_job::CancelToken,
    ) -> Result<Content, String> {
        if cancel.is_canceled() {
            return Err("preference IO canceled before dispatch".to_string());
        }
        let _guard = Self::open_and_acquire_lock(
            &self.path,
            deadline.min(Clock::real().deadline(Self::LOCK_TIMEOUT)),
            cancel,
        )?;
        if cancel.is_canceled() {
            return Err("preference IO canceled before file access".to_string());
        }
        if let Some(update) = &self.update {
            let (mut store, complete) =
                self.load_or_migrate_unlocked(&self.path, Some(self.kind))?;
            if !complete {
                return Err(
                    "cannot write session preferences while legacy migration is unresolved".into(),
                );
            }
            match update {
                SectionUpdate::Models(models) => store.models = models.clone(),
                SectionUpdate::Modes(modes) => store.modes = modes.clone(),
            }
            let bytes = Vec::<u8>::try_from(&store)?;
            AtomicFile::write(&self.path, &bytes).map_err(|error| error.to_string())?;
            return Ok(Content::Written);
        }
        let (store, _) = self.load_or_migrate_unlocked(&self.path, Some(self.kind))?;
        Ok(Content::from_store(self.kind, store))
    }

    #[cfg(any(feature = "app", test))]
    pub(crate) fn load_onboarding(path: &Path) -> Result<StoredOnboarding, String> {
        if path.parent().is_none() {
            return Ok(StoredOnboarding::default());
        }
        let _guard = Self::open_and_acquire_lock(
            path,
            Clock::real().deadline(Self::INTERACTIVE_LOCK_TIMEOUT),
            &vmux_job::CancelToken::none(),
        )?;
        let job = Self::read(&FilePath(path.to_path_buf()), Kind::Models);
        let (store, _) = job.load_or_migrate_unlocked(path, None)?;
        Ok(store.onboarding)
    }

    #[cfg(any(feature = "app", test))]
    pub(crate) fn save_onboarding(
        path: &Path,
        onboarding: &StoredOnboarding,
    ) -> Result<(), String> {
        if path.parent().is_none() {
            return Err("session preferences file has no parent".into());
        }
        let _guard = Self::open_and_acquire_lock(
            path,
            Clock::real().deadline(Self::INTERACTIVE_LOCK_TIMEOUT),
            &vmux_job::CancelToken::none(),
        )?;
        let job = Self::read(&FilePath(path.to_path_buf()), Kind::Models);
        let (mut store, complete) = job.load_or_migrate_unlocked(path, None)?;
        if !complete {
            return Err(
                "cannot save onboarding while legacy session preferences migration is unresolved"
                    .into(),
            );
        }
        store.onboarding = onboarding.clone();
        let bytes = Vec::<u8>::try_from(&store)?;
        AtomicFile::write(path, &bytes).map_err(|error| error.to_string())
    }

    #[cfg(test)]
    fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
        BoundedFile::read_regular(path, Self::ONBOARDING_MAX_BYTES)
    }
}

pub(super) struct PreferenceIoPlugin;

impl Plugin for PreferenceIoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<PreferenceIoOutcome>::default())
            .add_systems(Update, submit_preference_io.in_set(JobSet::Submit));
    }
}

#[derive(Component, Clone)]
pub(super) struct PendingPreferenceIo {
    pub(super) job: FileJob,
}

#[derive(Component)]
pub(super) struct PreferenceIoOutcome(pub(super) Option<Result<Content, String>>);

type PendingPreferenceIoQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingPreferenceIo,
        &'static OperationState,
    ),
    (
        With<Operation>,
        Without<BlockingTaskRunning<PreferenceIoOutcome>>,
    ),
>;

fn submit_preference_io(
    pending: PendingPreferenceIoQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = request.job.clone();
        if submit.spawn_with_cancel(entity, Lane::Short, move |cancel| {
            PreferenceIoOutcome(Some(job.execute_until_cancellable(
                Clock::real().deadline(FileJob::LOCK_TIMEOUT),
                &cancel,
            )))
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingPreferenceIo>()
                .try_insert(OperationState::Running);
        }
    }
}

trait PreferenceStorageIo {
    fn open_and_acquire_lock(
        path: &Path,
        deadline: Instant,
        cancel: &vmux_job::CancelToken,
    ) -> Result<std::fs::File, String>;

    fn load_or_migrate_unlocked(
        &self,
        path: &Path,
        strict_kind: Option<Kind>,
    ) -> Result<(StoredSessionPreferences, bool), String>;

    fn read_legacy_section<T: serde::de::DeserializeOwned>(
        &self,
        path: &Path,
        max_bytes: u64,
        strict: bool,
    ) -> Result<Option<Option<T>>, String>;

    fn migrate_legacy_unlocked(
        &self,
        parent: &Path,
        canonical: &Path,
        strict_kind: Option<Kind>,
    ) -> Result<(StoredSessionPreferences, bool), String>;
}

impl PreferenceStorageIo for FileJob {
    fn open_and_acquire_lock(
        path: &Path,
        deadline: Instant,
        cancel: &vmux_job::CancelToken,
    ) -> Result<std::fs::File, String> {
        let parent = path.parent().ok_or("preference file has no parent")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let name = path
            .file_name()
            .ok_or("preference file has no name")?
            .to_string_lossy();
        let lock_path = parent.join(format!(".{name}.lock"));
        let lock = FileLock::open_regular(&lock_path).map_err(|error| error.to_string())?;
        let clock = Clock::real();
        loop {
            if cancel.is_canceled() {
                return Err("preference IO canceled while waiting for the file lock".to_string());
            }
            if clock.now() >= deadline {
                return Err("preference file lock timed out".to_string());
            }
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
                Err(TryLockError::Error(error)) => return Err(error.to_string()),
                Err(TryLockError::WouldBlock) => {}
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn load_or_migrate_unlocked(
        &self,
        path: &Path,
        strict_kind: Option<Kind>,
    ) -> Result<(StoredSessionPreferences, bool), String> {
        if let Some(bytes) = BoundedFile::read_optional_regular(path, Content::MAX_BYTES as u64)
            .map_err(|error| error.to_string())?
        {
            return StoredSessionPreferences::try_from(bytes.as_slice()).map(|store| (store, true));
        }
        let Some(parent) = path.parent() else {
            return Ok((StoredSessionPreferences::default(), true));
        };
        self.migrate_legacy_unlocked(parent, path, strict_kind)
    }

    fn read_legacy_section<T: serde::de::DeserializeOwned>(
        &self,
        path: &Path,
        max_bytes: u64,
        strict: bool,
    ) -> Result<Option<Option<T>>, String> {
        let bytes = match BoundedFile::read_optional_regular(path, max_bytes) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Ok(None),
            Err(error) => {
                if strict {
                    return Err(error.to_string());
                }
                tracing::warn!(
                    "failed to read {}: {error}; leaving untouched",
                    path.display()
                );
                return Ok(Some(None));
            }
        };
        match serde_json::from_slice::<T>(&bytes) {
            Ok(value) => Ok(Some(Some(value))),
            Err(error) => {
                if strict {
                    return Err(error.to_string());
                }
                tracing::warn!(
                    "failed to migrate {}: {error}; leaving untouched",
                    path.display()
                );
                Ok(Some(None))
            }
        }
    }

    fn migrate_legacy_unlocked(
        &self,
        parent: &Path,
        canonical: &Path,
        strict_kind: Option<Kind>,
    ) -> Result<(StoredSessionPreferences, bool), String> {
        let models_path = parent.join(LEGACY_MODELS_FILE);
        let modes_path = parent.join(LEGACY_MODES_FILE);
        let onboarding_path = parent.join(LEGACY_ONBOARDING_FILE);
        let models = self.read_legacy_section::<BTreeMap<String, StoredModel>>(
            &models_path,
            Content::MAX_BYTES as u64,
            strict_kind == Some(Kind::Models),
        )?;
        let modes = self.read_legacy_section::<BTreeMap<String, StoredMode>>(
            &modes_path,
            Content::MAX_BYTES as u64,
            strict_kind == Some(Kind::Modes),
        )?;
        let onboarding = self.read_legacy_section::<StoredOnboarding>(
            &onboarding_path,
            Self::ONBOARDING_MAX_BYTES,
            false,
        )?;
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
            let bytes = Vec::<u8>::try_from(&store)?;
            AtomicFile::write(canonical, &bytes).map_err(|error| error.to_string())?;
            for legacy in migrated_paths {
                let mut backup = legacy.as_os_str().to_os_string();
                backup.push(".migrated");
                let _ = std::fs::rename(&legacy, Path::new(&backup));
            }
        }
        Ok((store, complete))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn onboarding_file_read_bounded_rejects_fifo_symlink_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("session-preferences.ron");
        std::fs::write(&regular, b"(version: 1)\n").unwrap();
        assert_eq!(FileJob::read_bounded(&regular).unwrap(), b"(version: 1)\n");

        let link = dir.path().join("link.ron");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert!(FileJob::read_bounded(&link).is_err());

        let fifo = dir.path().join("pipe.ron");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(FileJob::read_bounded(&fifo).is_err());

        let oversized = dir.path().join("huge.ron");
        std::fs::write(
            &oversized,
            vec![b'a'; FileJob::ONBOARDING_MAX_BYTES as usize + 1],
        )
        .unwrap();
        assert!(FileJob::read_bounded(&oversized).is_err());
    }
}
