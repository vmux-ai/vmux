use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub(crate) struct LeaseFsDriver;

impl LeaseFsDriver {
    pub(crate) fn open(path: &Path) -> std::io::Result<File> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).read(true).write(true).truncate(false);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path)?;
        if !file.metadata()?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Vmux data leases require a regular file",
            ));
        }
        Ok(file)
    }

    pub(crate) fn exclusive(path: &Path) -> std::io::Result<File> {
        let file = Self::open(path)?;
        file.try_lock().map_err(|error| {
            std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                format!(
                    "{} is in use: {error}. Quit the other Vmux instance first.",
                    path.display()
                ),
            )
        })?;
        Ok(file)
    }

    pub(crate) fn join(data: &Path, owner: &str) -> std::io::Result<File> {
        let path = data.join("runtime.lock");
        let mut file = Self::open(&path)?;
        match file.try_lock() {
            Ok(()) => {
                file.set_len(0)?;
                file.write_all(owner.as_bytes())?;
                file.flush()?;
                file.unlock()?;
            }
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
        file.try_lock_shared()
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::WouldBlock, error))?;
        file.seek(SeekFrom::Start(0))?;
        let mut active = String::new();
        file.read_to_string(&mut active)?;
        if active != owner {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                format!(
                    "Vmux data is held by {active}. Quit its windows and stop its service before switching builds."
                ),
            ));
        }
        Ok(file)
    }
}
