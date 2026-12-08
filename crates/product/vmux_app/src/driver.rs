use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read as _, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use vmux_job::Job;

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct IdentityLock;

impl IdentityLock {
    fn open(parent: &Path, exclusive: bool) -> std::io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let lock = options.open(parent.join("installation.lock"))?;
        if !lock.metadata()?.file_type().is_file() {
            return Err(std::io::Error::new(
                ErrorKind::InvalidInput,
                "installation lock must be a regular file",
            ));
        }
        loop {
            let result = if exclusive {
                lock.lock()
            } else {
                lock.lock_shared()
            };
            match result {
                Ok(()) => return Ok(lock),
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

#[derive(Clone, bevy_ecs::prelude::Component)]
#[component(immutable)]
pub(crate) struct Read {
    pub(crate) path: PathBuf,
}

impl Job for Read {
    type Output = Result<Option<Vec<u8>>, String>;

    fn run(self) -> Self::Output {
        self.read().map_err(|error| error.to_string())
    }
}

impl Read {
    fn read(self) -> std::io::Result<Option<Vec<u8>>> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| std::io::Error::other("installation identity needs a parent"))?;
        std::fs::create_dir_all(parent)?;
        let _lock = IdentityLock::open(parent, false)?;
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = match options.open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if !file.metadata()?.file_type().is_file() {
            return Err(std::io::Error::new(
                ErrorKind::InvalidInput,
                "installation identity must be a regular file",
            ));
        }
        let mut bytes = Vec::new();
        (&file).take(129).read_to_end(&mut bytes)?;
        if bytes.len() > 128 {
            return Err(std::io::Error::other(
                "installation identity exceeds 128 bytes",
            ));
        }
        file.sync_all()?;
        File::open(parent)?.sync_all()?;
        Ok(Some(bytes))
    }
}

#[derive(Clone, bevy_ecs::prelude::Component)]
#[component(immutable)]
pub(crate) struct Create {
    pub(crate) path: PathBuf,
    pub(crate) identity: String,
}

impl Job for Create {
    type Output = Result<bool, String>;

    fn run(self) -> Self::Output {
        self.create().map_err(|error| error.to_string())
    }
}

impl Create {
    fn create(self) -> std::io::Result<bool> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| std::io::Error::other("installation identity needs a parent"))?;
        std::fs::create_dir_all(parent)?;
        let _lock = IdentityLock::open(parent, true)?;
        match std::fs::symlink_metadata(&self.path) {
            Ok(_) => return Ok(false),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp_path = parent.join(format!(".installation-id.{}.{seq}.tmp", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW);
        let mut temp_file = options.open(&temp_path)?;
        let result = (|| {
            temp_file.write_all(self.identity.as_bytes())?;
            temp_file.sync_all()?;
            drop(temp_file);
            std::fs::rename(&temp_path, &self.path)?;
            File::open(parent)?.sync_all()?;
            Ok(true)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&temp_path);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_publishes_atomically_and_does_not_overwrite_existing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("installation-id");
        let first = Create {
            path: path.clone(),
            identity: "first-id".into(),
        }
        .run()
        .unwrap();
        assert!(first);
        let second = Create {
            path: path.clone(),
            identity: "second-id".into(),
        }
        .run()
        .unwrap();
        assert!(!second);
        assert_eq!(Read { path }.run().unwrap(), Some(b"first-id".to_vec()));
    }

    #[cfg(unix)]
    #[test]
    fn read_rejects_symlinks_and_fifos() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("secret");
        std::fs::write(&target, "secret").unwrap();
        let path = dir.path().join("installation-id");
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(Read { path: path.clone() }.run().is_err());

        std::fs::remove_file(&path).unwrap();
        let c_fifo = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(Read { path }.run().is_err());
    }
}
