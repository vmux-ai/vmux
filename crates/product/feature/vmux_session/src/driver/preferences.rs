use std::fs::TryLockError;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vmux_job::Job;
use vmux_path::AtomicFile;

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
        let mut lock_options = std::fs::OpenOptions::new();
        lock_options
            .create(true)
            .truncate(false)
            .read(true)
            .write(true);
        #[cfg(unix)]
        lock_options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let lock = lock_options
            .open(lock_path)
            .map_err(|error| error.to_string())?;
        if !lock
            .metadata()
            .map_err(|error| error.to_string())?
            .file_type()
            .is_file()
        {
            return Err("preference lock file must be a regular file".to_string());
        }
        self.acquire(&lock, deadline.min(Instant::now() + Self::LOCK_TIMEOUT))?;
        if vmux_job::BlockingCancellation::canceled() {
            return Err("preference IO canceled before file access".to_string());
        }
        if let Some(bytes) = &self.bytes {
            AtomicFile::write(&self.path, bytes).map_err(|error| error.to_string())?;
            return Ok(Content::Written);
        }
        let mut read_options = std::fs::OpenOptions::new();
        read_options.read(true);
        #[cfg(unix)]
        read_options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let source = match read_options.open(&self.path) {
            Ok(source) => source,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Content::empty(self.kind));
            }
            Err(error) => return Err(error.to_string()),
        };
        if !source
            .metadata()
            .map_err(|error| error.to_string())?
            .file_type()
            .is_file()
        {
            return Err("preference file must be a regular file".to_string());
        }
        let mut bytes = Vec::new();
        source
            .take(Content::MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > Content::MAX_BYTES {
            return Err("preference file exceeds the 16 MiB decoder limit".to_string());
        }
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
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path)?;
        let metadata = file.metadata()?;
        if !metadata.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "onboarding file must be a regular file",
            ));
        }
        if metadata.len() > Self::MAX_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "onboarding file exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(Self::MAX_BYTES.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "onboarding file exceeds size limit",
            ));
        }
        Ok(bytes)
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
