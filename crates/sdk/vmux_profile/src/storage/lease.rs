use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::platform::{Platform, ProfilePlatform};

struct LeaseFile(File);

impl LeaseFile {
    const MAX_OWNER_BYTES: u64 = 4096;
    const SHARED_LOCK_ATTEMPTS: usize = 50;
    const SHARED_LOCK_RETRY_DELAY: Duration = Duration::from_millis(5);

    fn try_lock_exclusive(&self) -> Result<(), std::fs::TryLockError> {
        loop {
            match self.0.try_lock() {
                Err(std::fs::TryLockError::Error(error))
                    if error.kind() == std::io::ErrorKind::Interrupted =>
                {
                    continue;
                }
                result => return result,
            }
        }
    }

    fn try_lock_shared(&self) -> Result<(), std::fs::TryLockError> {
        loop {
            match self.0.try_lock_shared() {
                Err(std::fs::TryLockError::Error(error))
                    if error.kind() == std::io::ErrorKind::Interrupted =>
                {
                    continue;
                }
                result => return result,
            }
        }
    }

    fn write_owner_and_downgrade(&self, owner: &str) -> std::io::Result<()> {
        let mut file = &self.0;
        file.seek(SeekFrom::Start(0))?;
        self.0.set_len(0)?;
        file.write_all(owner.as_bytes())?;
        file.flush()?;
        self.downgrade_to_shared()
    }

    fn read_owner(&self) -> std::io::Result<String> {
        let mut file = &self.0;
        file.seek(SeekFrom::Start(0))?;
        if self.0.metadata()?.len() > Self::MAX_OWNER_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Vmux runtime lock exceeds size limit",
            ));
        }
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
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

    fn downgrade_to_shared(&self) -> std::io::Result<()> {
        if !Platform::downgrade_lock_to_shared(&self.0)? {
            return self.lock_shared_with_retry();
        }
        Ok(())
    }

    fn lock_shared_with_retry(&self) -> std::io::Result<()> {
        for attempt in 0..Self::SHARED_LOCK_ATTEMPTS {
            match self.try_lock_shared() {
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

pub(crate) struct LeaseStorage(PathBuf);

impl LeaseStorage {
    pub(crate) fn open(path: &Path) -> std::io::Result<File> {
        let target = Self(path.to_path_buf());
        if let Some(parent) = target.0.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).read(true).write(true).truncate(false);
        Platform::apply_nofollow_nonblock(&mut options);
        let file = options.open(&target.0)?;
        if !file.metadata()?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Vmux data leases require a regular file",
            ));
        }
        Ok(file)
    }

    pub(crate) fn exclusive(path: &Path) -> std::io::Result<File> {
        let lease = LeaseFile(Self::open(path)?);
        match lease.try_lock_exclusive() {
            Ok(()) => Ok(lease.0),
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
        let lease = LeaseFile(Self::open(&path)?);
        match lease.try_lock_exclusive() {
            Ok(()) => lease.write_owner_and_downgrade(owner)?,
            Err(std::fs::TryLockError::WouldBlock) => lease.lock_shared_with_retry()?,
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
        let active = lease.read_owner()?;
        if active != owner {
            let _ = lease.0.unlock();
            if lease.try_lock_exclusive().is_ok() {
                lease.write_owner_and_downgrade(owner)?;
                let verified = lease.read_owner()?;
                if verified == owner {
                    return Ok(lease.0);
                }
                let _ = lease.0.unlock();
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
        Ok(lease.0)
    }

    pub(crate) fn read_shared(path: &Path) -> std::io::Result<String> {
        let lease = LeaseFile(Self::open(path)?);
        lease.lock_shared_with_retry()?;
        let active = lease.read_owner()?;
        let _ = lease.0.unlock();
        Ok(active)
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
            LeaseStorage::read_shared(&lock_path).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );

        let shared = LeaseFile(LeaseStorage::open(&lock_path).unwrap());
        shared.lock_shared_with_retry().unwrap();
        assert_eq!(
            LeaseStorage::join(dir.path(), "owner").unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        drop(shared);

        std::fs::write(&lock_path, [0xff, 0xfe, 0xfd]).unwrap();
        assert_eq!(
            LeaseStorage::read_shared(&lock_path).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
    }
}
