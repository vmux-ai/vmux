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
    const MAX_OWNER_BYTES: u64 = 4096;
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
        match Self::try_lock_exclusive(&file) {
            Ok(()) => Ok(file),
            Err(std::fs::TryLockError::WouldBlock) => Err(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                format!(
                    "{} is in use: would block. Quit the other Vmux instance first.",
                    path.display()
                ),
            )),
            Err(std::fs::TryLockError::Error(error)) => Err(error),
        }
    }

    pub(crate) fn join(data: &Path, owner: &str) -> std::io::Result<File> {
        let path = data.join("runtime.lock");
        let mut file = Self::open(&path)?;
        match Self::try_lock_exclusive(&file) {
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
        let active = Self::read_owner(&mut file)?;
        if active != owner {
            let _ = file.unlock();
            if Self::try_lock_exclusive(&file).is_ok() {
                file.seek(SeekFrom::Start(0))?;
                file.set_len(0)?;
                file.write_all(owner.as_bytes())?;
                file.flush()?;
                Self::downgrade_to_shared(&file)?;
                let verified = Self::read_owner(&mut file)?;
                if verified == owner {
                    return Ok(file);
                }
                let _ = file.unlock();
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WouldBlock,
                    format!(
                        "Vmux data is held by {verified}. Quit its windows and stop its service before switching builds."
                    ),
                ));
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
        let active = Self::read_owner(&mut file)?;
        let _ = file.unlock();
        Ok(active)
    }

    fn try_lock_exclusive(file: &File) -> Result<(), std::fs::TryLockError> {
        loop {
            match file.try_lock() {
                Err(std::fs::TryLockError::Error(error))
                    if error.kind() == std::io::ErrorKind::Interrupted =>
                {
                    continue;
                }
                result => return result,
            }
        }
    }

    fn try_lock_shared(file: &File) -> Result<(), std::fs::TryLockError> {
        loop {
            match file.try_lock_shared() {
                Err(std::fs::TryLockError::Error(error))
                    if error.kind() == std::io::ErrorKind::Interrupted =>
                {
                    continue;
                }
                result => return result,
            }
        }
    }

    fn read_owner(file: &mut File) -> std::io::Result<String> {
        file.seek(SeekFrom::Start(0))?;
        if file.metadata()?.len() > Self::MAX_OWNER_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Vmux runtime lock exceeds size limit",
            ));
        }
        let mut bytes = Vec::new();
        Read::by_ref(file)
            .take(Self::MAX_OWNER_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_OWNER_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Vmux runtime lock exceeds size limit",
            ));
        }
        String::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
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
            match Self::try_lock_shared(file) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_shared_and_join_reject_oversized_and_invalid_utf8_runtime_lock() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join("runtime.lock");
        std::fs::write(&lock_path, vec![b'x'; 4097]).unwrap();
        assert_eq!(
            LeaseFsDriver::read_shared(&lock_path).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );

        let shared = LeaseFsDriver::open(&lock_path).unwrap();
        LeaseFsDriver::lock_shared_with_retry(&shared).unwrap();
        assert_eq!(
            LeaseFsDriver::join(dir.path(), "owner").unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        drop(shared);

        std::fs::write(&lock_path, [0xff, 0xfe, 0xfd]).unwrap();
        assert_eq!(
            LeaseFsDriver::read_shared(&lock_path).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
    }
}
