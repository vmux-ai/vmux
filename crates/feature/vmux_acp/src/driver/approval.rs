use std::fs::TryLockError;
use std::hash::{DefaultHasher, Hasher};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use vmux_job::Job;

use crate::approval::codec::{Content, Json};

#[derive(Clone)]
pub(crate) struct FileJob {
    path: PathBuf,
    bytes: Option<Arc<[u8]>>,
    expected: Option<u64>,
}

impl FileJob {
    pub(crate) fn read(path: PathBuf) -> Self {
        Self {
            path,
            bytes: None,
            expected: None,
        }
    }

    pub(crate) fn write(path: PathBuf, bytes: Vec<u8>, expected: Option<u64>) -> Self {
        Self {
            path,
            bytes: Some(bytes.into()),
            expected,
        }
    }

    pub(crate) fn execute(&self, deadline: Instant) -> Result<Content, String> {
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
            .take(Json::LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() > Json::LIMIT {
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
pub(crate) struct ScopeJob(pub(crate) PathBuf);

impl ScopeJob {
    pub(crate) fn execute(&self) -> Result<(Option<PathBuf>, Option<PathBuf>), String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_refuses_a_changed_file_and_preserves_the_external_update() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("approvals.json");
        let original = br#"{"by_agent":{"one":{"/scope":["edit"]}}}"#;
        std::fs::write(&path, original).unwrap();
        let Content::Read { fingerprint, .. } = FileJob::read(path.clone())
            .execute(Instant::now() + Duration::from_secs(2))
            .unwrap()
        else {
            panic!("read returned no records");
        };
        let replacement = br#"{"by_agent":{"other":{"/scope":["run"]}}}"#;
        std::fs::write(&path, replacement).unwrap();
        let result = FileJob::write(path.clone(), original.to_vec(), fingerprint)
            .execute(Instant::now() + Duration::from_secs(2));
        assert!(result.is_err());
        assert_eq!(std::fs::read(path).unwrap(), replacement);
    }

    #[test]
    fn oversized_input_is_refused_before_decoding_or_replacement() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("approvals.json");
        let source = std::fs::File::create(&path).unwrap();
        source.set_len(16 * 1024 * 1024 + 1).unwrap();
        assert!(
            FileJob::read(path.clone())
                .execute(Instant::now() + Duration::from_secs(2))
                .is_err()
        );
        assert_eq!(std::fs::metadata(path).unwrap().len(), 16 * 1024 * 1024 + 1);
    }

    #[test]
    fn a_held_lock_obeys_the_supplied_deadline_without_changing_the_file() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("approvals.json");
        let original = br#"{"by_agent":{}}"#;
        std::fs::write(&path, original).unwrap();
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(directory.path().join(".approvals.json.lock"))
            .unwrap();
        lock.lock().unwrap();
        let start = Instant::now();
        assert!(
            FileJob::read(path.clone())
                .execute(start + Duration::from_millis(40))
                .is_err()
        );
        assert!(start.elapsed() < Duration::from_secs(1));
        assert_eq!(std::fs::read(path).unwrap(), original);
    }
}
