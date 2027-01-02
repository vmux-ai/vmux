use std::fs::{File, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::thread;
use std::time::Duration;

use vmux_path::{ExclusiveFileLock, FileLock, SharedFileLock};

use crate::platform::LockDowngradedToShared;

const MAX_OWNER_BYTES: u64 = 4096;
const SHARED_LOCK_ATTEMPTS: usize = 50;
const SHARED_LOCK_RETRY_DELAY: Duration = Duration::from_millis(5);

struct SharedLeaseLocked(());

impl TryFrom<&File> for SharedLeaseLocked {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        for attempt in 0..SHARED_LOCK_ATTEMPTS {
            match SharedFileLock::try_from(file) {
                Ok(SharedFileLock) => return Ok(Self(())),
                Err(TryLockError::WouldBlock) if attempt + 1 < SHARED_LOCK_ATTEMPTS => {
                    thread::sleep(SHARED_LOCK_RETRY_DELAY);
                }
                Err(TryLockError::WouldBlock) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "Vmux runtime lock is held exclusively by another process",
                    ));
                }
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        unreachable!()
    }
}

struct LeaseOwnerWritten(());

impl TryFrom<(&File, &str)> for LeaseOwnerWritten {
    type Error = io::Error;

    fn try_from((raw, owner): (&File, &str)) -> io::Result<Self> {
        let mut file = raw;
        file.seek(SeekFrom::Start(0))?;
        raw.set_len(0)?;
        file.write_all(owner.as_bytes())?;
        file.flush()?;
        if !LockDowngradedToShared::try_from(raw)?.0 {
            let _ = SharedLeaseLocked::try_from(raw)?;
        }
        Ok(Self(()))
    }
}

struct LeaseOwner(String);

impl TryFrom<&File> for LeaseOwner {
    type Error = io::Error;

    fn try_from(raw: &File) -> io::Result<Self> {
        let mut file = raw;
        file.seek(SeekFrom::Start(0))?;
        if raw.metadata()?.len() > MAX_OWNER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Vmux runtime lock exceeds size limit",
            ));
        }
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
            .take(MAX_OWNER_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_OWNER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Vmux runtime lock exceeds size limit",
            ));
        }
        String::from_utf8(bytes)
            .map(Self)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

pub(crate) struct ExclusiveLease(pub(crate) File);

impl TryFrom<&Path> for ExclusiveLease {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let file = FileLock::try_from(path)?.0;
        match ExclusiveFileLock::try_from(&file) {
            Ok(ExclusiveFileLock) => Ok(Self(file)),
            Err(TryLockError::WouldBlock) => Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                format!(
                    "{} is in use: would block. Quit the other Vmux instance first.",
                    path.display()
                ),
            )),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }
}

#[derive(Debug)]
pub(crate) struct JoinedLease(pub(crate) File);

impl TryFrom<(&Path, &str)> for JoinedLease {
    type Error = io::Error;

    fn try_from((data, owner): (&Path, &str)) -> io::Result<Self> {
        let path = data.join("runtime.lock");
        let file = FileLock::try_from(path.as_path())?.0;
        match ExclusiveFileLock::try_from(&file) {
            Ok(ExclusiveFileLock) => {
                let _ = LeaseOwnerWritten::try_from((&file, owner))?;
            }
            Err(TryLockError::WouldBlock) => {
                let _ = SharedLeaseLocked::try_from(&file)?;
            }
            Err(TryLockError::Error(error)) => return Err(error),
        }
        let active = LeaseOwner::try_from(&file)?.0;
        if active != owner {
            let _ = file.unlock();
            if ExclusiveFileLock::try_from(&file).is_ok() {
                let _ = LeaseOwnerWritten::try_from((&file, owner))?;
                let verified = LeaseOwner::try_from(&file)?.0;
                if verified == owner {
                    return Ok(Self(file));
                }
                let _ = file.unlock();
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    format!(
                        "Vmux data is held by {verified}. Quit its windows and stop its service before switching builds."
                    ),
                ));
            }
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                format!(
                    "Vmux data is held by {active}. Quit its windows and stop its service before switching builds."
                ),
            ));
        }
        Ok(Self(file))
    }
}

#[derive(Debug)]
pub(crate) struct SharedLeaseOwner(pub(crate) String);

impl TryFrom<&Path> for SharedLeaseOwner {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let file = FileLock::try_from(path)?.0;
        let _ = SharedLeaseLocked::try_from(&file)?;
        let active = LeaseOwner::try_from(&file)?.0;
        let _ = file.unlock();
        Ok(Self(active))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn read_shared_and_join_reject_oversized_and_invalid_utf8_runtime_lock() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join("runtime.lock");
        fs::write(&lock_path, vec![b'x'; 4097]).unwrap();
        assert_eq!(
            SharedLeaseOwner::try_from(lock_path.as_path())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );

        let shared = FileLock::try_from(lock_path.as_path()).unwrap().0;
        SharedLeaseLocked::try_from(&shared).unwrap();
        assert_eq!(
            JoinedLease::try_from((dir.path(), "owner"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        drop(shared);

        fs::write(&lock_path, [0xff, 0xfe, 0xfd]).unwrap();
        assert_eq!(
            SharedLeaseOwner::try_from(lock_path.as_path())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }
}
