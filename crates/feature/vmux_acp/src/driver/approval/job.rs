use std::fs::TryLockError;
use std::hash::{DefaultHasher, Hasher};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vmux_job::Job;

use super::codec::{Content, Json};

#[derive(Clone)]
pub(super) struct FileJob {
    path: PathBuf,
    bytes: Option<Arc<[u8]>>,
    expected: Option<u64>,
}

impl FileJob {
    pub(super) const LIMIT: usize = 16 * 1024 * 1024;

    pub(super) fn read(path: PathBuf) -> Self {
        Self {
            path,
            bytes: None,
            expected: None,
        }
    }

    pub(super) fn write(path: PathBuf, bytes: Vec<u8>, expected: Option<u64>) -> Self {
        Self {
            path,
            bytes: Some(bytes.into()),
            expected,
        }
    }

    pub(super) fn execute(&self, deadline: Instant) -> Result<Content, String> {
        if vmux_job::BlockingCancellation::canceled() {
            return Err("approval IO canceled before dispatch".into());
        }
        let parent = self.path.parent().ok_or("approval file has no parent")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let name = self
            .path
            .file_name()
            .ok_or("approval file has no name")?
            .to_string_lossy();
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(parent.join(format!(".{name}.lock")))
            .map_err(|error| error.to_string())?;
        let deadline = deadline.min(Instant::now() + Duration::from_secs(2));
        loop {
            if vmux_job::BlockingCancellation::canceled() {
                return Err("approval lock canceled".into());
            }
            if Instant::now() >= deadline {
                return Err("approval file lock timed out".into());
            }
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(10)),
                Err(TryLockError::Error(error)) => return Err(error.to_string()),
            }
        }
        if vmux_job::BlockingCancellation::canceled() {
            return Err("approval IO canceled before file access".into());
        }
        let original = self.read_bytes()?;
        let fingerprint = original.as_ref().map(|bytes| Self::fingerprint(bytes));
        if let Some(bytes) = &self.bytes {
            if fingerprint != self.expected {
                return Err("approval file changed before replacement write".into());
            }
            vmux_path::AtomicFile::write(&self.path, bytes).map_err(|error| error.to_string())?;
            return Ok(Content::Written(Self::fingerprint(bytes)));
        }
        let records = if let Some(bytes) = original {
            Json::decode(&bytes)?
        } else {
            Vec::new()
        };
        Ok(Content::Read {
            records,
            fingerprint,
        })
    }

    fn read_bytes(&self) -> Result<Option<Vec<u8>>, String> {
        let source = match std::fs::File::open(&self.path) {
            Ok(source) => source,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let mut bytes = Vec::new();
        source
            .take(Self::LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > Self::LIMIT {
            return Err("approval file exceeds the 16 MiB decoder limit".into());
        }
        Ok(Some(bytes))
    }

    fn fingerprint(bytes: &[u8]) -> u64 {
        let mut hash = DefaultHasher::new();
        hash.write(bytes);
        hash.finish()
    }
}

impl Job for FileJob {
    type Output = Result<Content, String>;

    fn run(self) -> Self::Output {
        self.execute(Instant::now() + Duration::from_secs(2))
    }
}

#[derive(Clone)]
pub(super) struct ScopeJob(pub(super) PathBuf);

impl ScopeJob {
    pub(super) fn execute(&self) -> Result<(Option<PathBuf>, Option<PathBuf>), String> {
        if vmux_job::BlockingCancellation::canceled() {
            return Err("approval scope resolution canceled".into());
        }
        let repository = vmux_git::worktree::CheckoutInfo::try_from(self.0.as_path())
            .ok()
            .map(|checkout| checkout.common_dir);
        let directory = std::fs::canonicalize(&self.0).ok();
        Ok((repository, directory))
    }
}

impl Job for ScopeJob {
    type Output = Result<(Option<PathBuf>, Option<PathBuf>), String>;

    fn run(self) -> Self::Output {
        self.execute()
    }
}
