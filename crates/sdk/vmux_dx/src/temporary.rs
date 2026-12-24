use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::Result;
use crate::fs_jobs::CreateDir;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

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
    guard: TemporaryGuard,
}

impl Temporary {
    pub fn create(parent: &Path, name: &str) -> Result<Self> {
        let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("{name}-{}-{time}-{seq}", std::process::id()));
        CreateDir::try_from(path.clone())?;
        crate::platform::PermissionsModeSet::try_from((path.as_ref(), 0o700))
            .map(|value| value.0)?;
        Ok(Self {
            guard: TemporaryGuard {
                path,
                retained: Arc::new(AtomicBool::new(false)),
            },
        })
    }

    pub fn path(&self) -> &Path {
        &self.guard.path
    }

    #[cfg(feature = "development")]
    pub fn retention(&self) -> Arc<AtomicBool> {
        self.guard.retained.clone()
    }
}
