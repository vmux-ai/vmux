use std::fs::TryLockError;
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vmux_job::Job;
use vmux_path::AtomicFile;

use super::storage::Content;
use crate::preferences::{FilePath, Kind};

#[derive(Clone)]
pub(super) struct FileJob {
    path: std::path::PathBuf,
    kind: Kind,
    bytes: Option<Arc<[u8]>>,
}

impl FileJob {
    const LOCK_TIMEOUT: Duration = Duration::from_secs(2);

    pub(super) fn read(path: &FilePath, kind: Kind) -> Self {
        Self {
            path: path.0.clone(),
            kind,
            bytes: None,
        }
    }

    pub(super) fn write(path: &FilePath, kind: Kind, bytes: Vec<u8>) -> Self {
        Self {
            path: path.0.clone(),
            kind,
            bytes: Some(bytes.into()),
        }
    }

    fn execute(&self) -> Result<Content, String> {
        self.execute_until(Instant::now() + Self::LOCK_TIMEOUT)
    }

    pub(super) fn execute_until(&self, deadline: Instant) -> Result<Content, String> {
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
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)
            .map_err(|error| error.to_string())?;
        self.acquire(&lock, deadline.min(Instant::now() + Self::LOCK_TIMEOUT))?;
        if vmux_job::BlockingCancellation::canceled() {
            return Err("preference IO canceled before file access".to_string());
        }
        if let Some(bytes) = &self.bytes {
            AtomicFile::write(&self.path, bytes).map_err(|error| error.to_string())?;
            return Ok(Content::Written);
        }
        let source = match std::fs::File::open(&self.path) {
            Ok(source) => source,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Content::empty(self.kind));
            }
            Err(error) => return Err(error.to_string()),
        };
        let mut bytes = Vec::new();
        source
            .take(16 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > 16 * 1024 * 1024 {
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
