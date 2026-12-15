use std::collections::BTreeMap;
use std::fs::TryLockError;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use vmux_job::Job;
use vmux_path::{AtomicFile, BoundedFile, FileLock};

use crate::preferences::codec::{
    SectionUpdate, StoredMode, StoredModel, StoredOnboarding, StoredSessionPreferences,
};
use crate::preferences::{Content, FilePath, Kind};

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

    fn execute(&self) -> Result<Content, String> {
        self.execute_until(Instant::now() + Self::LOCK_TIMEOUT)
    }

    pub(crate) fn execute_until(&self, deadline: Instant) -> Result<Content, String> {
        if vmux_job::BlockingCancellation::canceled() {
            return Err("preference IO canceled before dispatch".to_string());
        }
        let parent = self.path.parent().ok_or("preference file has no parent")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let lock = Self::open_and_acquire_lock(
            &self.path,
            deadline.min(Instant::now() + Self::LOCK_TIMEOUT),
        )?;
        let _guard = lock;
        if vmux_job::BlockingCancellation::canceled() {
            return Err("preference IO canceled before file access".to_string());
        }
        if let Some(update) = &self.update {
            let mut store = match self.load_or_migrate_unlocked(&self.path, Some(self.kind)) {
                Ok(store) => store,
                Err(_) if !self.path.exists() => StoredSessionPreferences::default(),
                Err(error) => return Err(error),
            };
            match update {
                SectionUpdate::Models(models) => store.models = models.clone(),
                SectionUpdate::Modes(modes) => store.modes = modes.clone(),
            }
            let bytes = store.encode_ron()?;
            AtomicFile::write(&self.path, &bytes).map_err(|error| error.to_string())?;
            return Ok(Content::Written);
        }
        let store = self.load_or_migrate_unlocked(&self.path, Some(self.kind))?;
        Ok(Content::from_store(self.kind, store))
    }

    fn open_and_acquire_lock(path: &Path, deadline: Instant) -> Result<std::fs::File, String> {
        let parent = path.parent().ok_or("preference file has no parent")?;
        let name = path
            .file_name()
            .ok_or("preference file has no name")?
            .to_string_lossy();
        let lock_path = parent.join(format!(".{name}.lock"));
        let lock = FileLock::open_regular(&lock_path).map_err(|error| error.to_string())?;
        loop {
            if vmux_job::BlockingCancellation::canceled() {
                return Err("preference IO canceled while waiting for the file lock".to_string());
            }
            if Instant::now() >= deadline {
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
    ) -> Result<StoredSessionPreferences, String> {
        if let Some(bytes) = BoundedFile::read_optional_regular(path, Content::MAX_BYTES as u64)
            .map_err(|error| error.to_string())?
        {
            return StoredSessionPreferences::decode_ron(&bytes);
        }
        let Some(parent) = path.parent() else {
            return Ok(StoredSessionPreferences::default());
        };
        Self::migrate_legacy_unlocked(parent, path, strict_kind)
    }

    fn migrate_legacy_unlocked(
        parent: &Path,
        canonical: &Path,
        strict_kind: Option<Kind>,
    ) -> Result<StoredSessionPreferences, String> {
        let models_path = parent.join(LEGACY_MODELS_FILE);
        let modes_path = parent.join(LEGACY_MODES_FILE);
        let onboarding_path = parent.join(LEGACY_ONBOARDING_FILE);
        let models_raw =
            BoundedFile::read_optional_regular(&models_path, Content::MAX_BYTES as u64)
                .map_err(|error| error.to_string())?;
        let modes_raw = BoundedFile::read_optional_regular(&modes_path, Content::MAX_BYTES as u64)
            .map_err(|error| error.to_string())?;
        let onboarding_raw =
            BoundedFile::read_optional_regular(&onboarding_path, OnboardingFile::MAX_BYTES)
                .map_err(|error| error.to_string())?;
        if models_raw.is_none() && modes_raw.is_none() && onboarding_raw.is_none() {
            return Ok(StoredSessionPreferences::default());
        }
        let mut store = StoredSessionPreferences::default();
        let mut migrated_paths = Vec::new();
        let mut had_corrupt_legacy = false;
        if let Some(bytes) = models_raw {
            match serde_json::from_slice::<BTreeMap<String, StoredModel>>(&bytes) {
                Ok(models) => {
                    store.models = models;
                    migrated_paths.push(models_path);
                }
                Err(error) => {
                    if strict_kind == Some(Kind::Models) {
                        return Err(error.to_string());
                    }
                    had_corrupt_legacy = true;
                    tracing::warn!(
                        "failed to migrate {}: {error}; leaving legacy file untouched",
                        models_path.display()
                    );
                }
            }
        }
        if let Some(bytes) = modes_raw {
            match serde_json::from_slice::<BTreeMap<String, StoredMode>>(&bytes) {
                Ok(modes) => {
                    store.modes = modes;
                    migrated_paths.push(modes_path);
                }
                Err(error) => {
                    if strict_kind == Some(Kind::Modes) {
                        return Err(error.to_string());
                    }
                    had_corrupt_legacy = true;
                    tracing::warn!(
                        "failed to migrate {}: {error}; leaving legacy file untouched",
                        modes_path.display()
                    );
                }
            }
        }
        if let Some(bytes) = onboarding_raw {
            match serde_json::from_slice::<StoredOnboarding>(&bytes) {
                Ok(mut onboarding) => {
                    if onboarding.schema != 2 {
                        onboarding.schema = 2;
                        onboarding.session_id.clear();
                    }
                    store.onboarding = onboarding;
                    migrated_paths.push(onboarding_path);
                }
                Err(error) => {
                    had_corrupt_legacy = true;
                    tracing::warn!(
                        "failed to migrate {}: {error}; leaving legacy file untouched",
                        onboarding_path.display()
                    );
                }
            }
        }
        if !had_corrupt_legacy && !migrated_paths.is_empty() {
            let bytes = store.encode_ron()?;
            AtomicFile::write(canonical, &bytes).map_err(|error| error.to_string())?;
            for legacy in migrated_paths {
                let mut backup = legacy.as_os_str().to_os_string();
                backup.push(".migrated");
                let _ = std::fs::rename(&legacy, Path::new(&backup));
            }
        }
        Ok(store)
    }
}

impl Job for FileJob {
    type Output = Result<Content, String>;

    fn run(self) -> Self::Output {
        self.execute()
    }
}

pub(crate) struct OnboardingFile;

impl OnboardingFile {
    pub(crate) const MAX_BYTES: u64 = 256 * 1024;

    #[cfg(test)]
    pub(crate) fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
        BoundedFile::read_regular(path, Self::MAX_BYTES)
    }

    pub(crate) fn load_onboarding(path: &Path) -> Result<StoredOnboarding, String> {
        let Some(parent) = path.parent() else {
            return Ok(StoredOnboarding::default());
        };
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let lock = FileJob::open_and_acquire_lock(path, Instant::now() + FileJob::LOCK_TIMEOUT)?;
        let _guard = lock;
        let job = FileJob::read(&FilePath(path.to_path_buf()), Kind::Models);
        let store = job.load_or_migrate_unlocked(path, None)?;
        Ok(store.onboarding)
    }

    pub(crate) fn save_onboarding(
        path: &Path,
        onboarding: &StoredOnboarding,
    ) -> Result<(), String> {
        let Some(parent) = path.parent() else {
            return Err("session preferences file has no parent".into());
        };
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let lock = FileJob::open_and_acquire_lock(path, Instant::now() + FileJob::LOCK_TIMEOUT)?;
        let _guard = lock;
        let job = FileJob::read(&FilePath(path.to_path_buf()), Kind::Models);
        let mut store = job.load_or_migrate_unlocked(path, None).unwrap_or_default();
        store.onboarding = onboarding.clone();
        let bytes = store.encode_ron()?;
        AtomicFile::write(path, &bytes).map_err(|error| error.to_string())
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
        assert_eq!(
            OnboardingFile::read_bounded(&regular).unwrap(),
            b"(version: 1)\n"
        );

        let link = dir.path().join("link.ron");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert!(OnboardingFile::read_bounded(&link).is_err());

        let fifo = dir.path().join("pipe.ron");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(OnboardingFile::read_bounded(&fifo).is_err());

        let oversized = dir.path().join("huge.ron");
        std::fs::write(
            &oversized,
            vec![b'a'; OnboardingFile::MAX_BYTES as usize + 1],
        )
        .unwrap();
        assert!(OnboardingFile::read_bounded(&oversized).is_err());
    }
}
