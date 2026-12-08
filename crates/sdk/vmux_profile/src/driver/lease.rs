use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::Duration;

pub(crate) struct LeaseFsDriver;

impl LeaseFsDriver {
    const SHARED_LOCK_ATTEMPTS: usize = 50;
    const SHARED_LOCK_RETRY_DELAY: Duration = Duration::from_millis(5);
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
                file.seek(SeekFrom::Start(0))?;
                file.set_len(0)?;
                file.write_all(owner.as_bytes())?;
                file.flush()?;
                Self::downgrade_to_shared(&file)?;
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                Self::lock_shared_with_retry(&file)?;
            }
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
        file.seek(SeekFrom::Start(0))?;
        let mut active = String::new();
        file.read_to_string(&mut active)?;
        if active != owner {
            let _ = file.unlock();
            if file.try_lock().is_ok() {
                file.seek(SeekFrom::Start(0))?;
                file.set_len(0)?;
                file.write_all(owner.as_bytes())?;
                file.flush()?;
                Self::downgrade_to_shared(&file)?;
                return Ok(file);
            }
            return Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                format!(
                    "Vmux data is held by {active}. Quit its windows and stop its service before switching builds."
                ),
            ));
        }
        Ok(file)
    }

    pub(crate) fn read_shared(path: &Path) -> std::io::Result<String> {
        let mut file = Self::open(path)?;
        Self::lock_shared_with_retry(&file)?;
        file.seek(SeekFrom::Start(0))?;
        let mut active = String::new();
        file.read_to_string(&mut active)?;
        let _ = file.unlock();
        Ok(active)
    }

    #[cfg(unix)]
    fn downgrade_to_shared(file: &File) -> std::io::Result<()> {
        loop {
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) };
            if rc == 0 {
                return Ok(());
            }
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == std::io::ErrorKind::WouldBlock {
                return Self::lock_shared_with_retry(file);
            }
            return Err(error);
        }
    }

    #[cfg(not(unix))]
    fn downgrade_to_shared(file: &File) -> std::io::Result<()> {
        file.unlock()?;
        Self::lock_shared_with_retry(file)
    }

    fn lock_shared_with_retry(file: &File) -> std::io::Result<()> {
        for attempt in 0..Self::SHARED_LOCK_ATTEMPTS {
            match file.try_lock_shared() {
                Ok(()) => return Ok(()),
                Err(std::fs::TryLockError::WouldBlock)
                    if attempt + 1 < Self::SHARED_LOCK_ATTEMPTS =>
                {
                    std::thread::sleep(Self::SHARED_LOCK_RETRY_DELAY);
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::WouldBlock,
                        "Vmux runtime lock is held exclusively by another process",
                    ));
                }
                Err(std::fs::TryLockError::Error(error)) => return Err(error),
            }
        }
        unreachable!()
    }
}
