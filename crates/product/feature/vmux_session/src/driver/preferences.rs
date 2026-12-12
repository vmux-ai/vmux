use std::fs::TryLockError;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vmux_job::Job;
use vmux_path::{AtomicFile, BoundedFile, FileLock};

use crate::preferences::{Content, FilePath, Kind};

#[derive(Clone)]
pub(crate) struct FileJob {
    path: std::path::PathBuf,
    kind: Kind,
    bytes: Option<Arc<[u8]>>,
}

impl FileJob {
    const LOCK_TIMEOUT: Duration = Duration::from_secs(2);

    pub(crate) fn read(path: &FilePath, kind: Kind) -> Self {
        Self {
            path: path.0.clone(),
            kind,
            bytes: None,
        }
    }

    pub(crate) fn write(path: &FilePath, kind: Kind, bytes: Vec<u8>) -> Self {
        Self {
            path: path.0.clone(),
            kind,
            bytes: Some(bytes.into()),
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
        let name = self
            .path
            .file_name()
            .ok_or("preference file has no name")?
            .to_string_lossy();
        let lock_path = parent.join(format!(".{name}.lock"));
        let lock = FileLock::open_regular(&lock_path).map_err(|error| error.to_string())?;
        self.acquire(&lock, deadline.min(Instant::now() + Self::LOCK_TIMEOUT))?;
        if vmux_job::BlockingCancellation::canceled() {
            return Err("preference IO canceled before file access".to_string());
        }
        if let Some(bytes) = &self.bytes {
            AtomicFile::write(&self.path, bytes).map_err(|error| error.to_string())?;
            return Ok(Content::Written);
        }
        let Some(bytes) = BoundedFile::read_optional_regular(&self.path, Content::MAX_BYTES as u64)
            .map_err(|error| error.to_string())?
        else {
            return Ok(Content::empty(self.kind));
        };
        Content::decode(self.kind, &bytes)
    }

    fn acquire(&self, lock: &std::fs::File, deadline: Instant) -> Result<(), String> {
        loop {
            if vmux_job::BlockingCancellation::canceled() {
                return Err("preference IO canceled while waiting for the file lock".to_string());
            }
            if Instant::now() >= deadline {
                return Err("preference file lock timed out".to_string());
            }
            match lock.try_lock() {
                Ok(()) => return Ok(()),
                Err(TryLockError::Error(error)) => return Err(error.to_string()),
                Err(TryLockError::WouldBlock) => {}
            }
            std::thread::sleep(Duration::from_millis(10));
        }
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

    pub(crate) fn read_bounded(path: &std::path::Path) -> std::io::Result<Vec<u8>> {
        BoundedFile::read_regular(path, Self::MAX_BYTES)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn onboarding_file_read_bounded_rejects_fifo_symlink_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("onboarding.json");
        std::fs::write(&regular, br#"{"schema":2}"#).unwrap();
        assert_eq!(
            OnboardingFile::read_bounded(&regular).unwrap(),
            br#"{"schema":2}"#
        );

        let link = dir.path().join("link.json");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert!(OnboardingFile::read_bounded(&link).is_err());

        let fifo = dir.path().join("pipe.json");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(OnboardingFile::read_bounded(&fifo).is_err());

        let oversized = dir.path().join("huge.json");
        std::fs::write(
            &oversized,
            vec![b'a'; OnboardingFile::MAX_BYTES as usize + 1],
        )
        .unwrap();
        assert!(OnboardingFile::read_bounded(&oversized).is_err());
    }
}
