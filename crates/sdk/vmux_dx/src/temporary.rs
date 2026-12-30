use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::Result;
use crate::fs_jobs::CreateDir;

struct TemporaryGuard {
    path: PathBuf,
    retained: Arc<AtomicBool>,
}

impl Drop for TemporaryGuard {
    fn drop(&mut self) {
        if !self.retained.load(Ordering::Acquire) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

pub struct Temporary {
    pub path: PathBuf,
    guard: TemporaryGuard,
}

impl<P: AsRef<Path>, S: AsRef<str>> TryFrom<(P, S)> for Temporary {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((parent, name): (P, S)) -> Result<Self> {
        let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let seq = vmux_path::AtomicFile::next_temp_sequence();
        let path =
            parent
                .as_ref()
                .join(format!("{}-{}-{time}-{seq}", name.as_ref(), process::id()));
        CreateDir::try_from(path.clone())?;
        crate::platform::PermissionsModeSet::try_from((path.as_ref(), 0o700))
            .map(|value| value.0)?;
        Ok(Self {
            path: path.clone(),
            guard: TemporaryGuard {
                path,
                retained: Arc::new(AtomicBool::new(false)),
            },
        })
    }
}

impl AsRef<Path> for Temporary {
    fn as_ref(&self) -> &Path {
        &self.guard.path
    }
}

#[cfg(feature = "development")]
impl From<&Temporary> for Arc<AtomicBool> {
    fn from(temporary: &Temporary) -> Self {
        temporary.guard.retained.clone()
    }
}
