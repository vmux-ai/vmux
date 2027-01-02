use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::platform::{ParentDirSynced, RegularOpenFlagsApplied};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundedFile {
    pub path: PathBuf,
    pub max_bytes: u64,
}

impl From<(&Path, u64)> for BoundedFile {
    fn from((path, max_bytes): (&Path, u64)) -> Self {
        Self {
            path: path.to_path_buf(),
            max_bytes,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundedRegular<'a>(pub &'a Path, pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundedSymlink<'a>(pub &'a Path, pub u64);

#[derive(Clone, Copy)]
struct BoundedRead<'a>(&'a Path, u64, bool);

impl TryFrom<BoundedRead<'_>> for Vec<u8> {
    type Error = io::Error;

    fn try_from(
        BoundedRead(path, max_bytes, follow_symlinks): BoundedRead<'_>,
    ) -> io::Result<Self> {
        if !follow_symlinks {
            let pre_meta = fs::symlink_metadata(path)?;
            if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "path must be a regular file",
                ));
            }
            if pre_meta.len() > max_bytes {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "file exceeds size limit",
                ));
            }
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = RegularOpenFlagsApplied::from((&mut options, follow_symlinks));
        let opened = options.open(path)?;
        let metadata = opened.metadata()?;
        if !metadata.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path must be a regular file",
            ));
        }
        if metadata.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        opened
            .take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        Ok(bytes)
    }
}

impl TryFrom<BoundedRead<'_>> for String {
    type Error = io::Error;

    fn try_from(read: BoundedRead<'_>) -> io::Result<Self> {
        Self::from_utf8(Vec::try_from(read)?)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

impl TryFrom<BoundedRead<'_>> for Option<Vec<u8>> {
    type Error = io::Error;

    fn try_from(read: BoundedRead<'_>) -> io::Result<Self> {
        match Vec::try_from(read) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl TryFrom<BoundedRead<'_>> for Option<String> {
    type Error = io::Error;

    fn try_from(read: BoundedRead<'_>) -> io::Result<Self> {
        Option::<Vec<u8>>::try_from(read)?
            .map(|bytes| {
                String::from_utf8(bytes)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
            })
            .transpose()
    }
}

impl TryFrom<BoundedRegular<'_>> for Vec<u8> {
    type Error = io::Error;

    fn try_from(BoundedRegular(path, max_bytes): BoundedRegular<'_>) -> io::Result<Self> {
        Self::try_from(BoundedRead(path, max_bytes, false))
    }
}

impl TryFrom<BoundedRegular<'_>> for String {
    type Error = io::Error;

    fn try_from(BoundedRegular(path, max_bytes): BoundedRegular<'_>) -> io::Result<Self> {
        Self::try_from(BoundedRead(path, max_bytes, false))
    }
}

impl TryFrom<BoundedRegular<'_>> for Option<Vec<u8>> {
    type Error = io::Error;

    fn try_from(BoundedRegular(path, max_bytes): BoundedRegular<'_>) -> io::Result<Self> {
        Self::try_from(BoundedRead(path, max_bytes, false))
    }
}

impl TryFrom<BoundedRegular<'_>> for Option<String> {
    type Error = io::Error;

    fn try_from(BoundedRegular(path, max_bytes): BoundedRegular<'_>) -> io::Result<Self> {
        Self::try_from(BoundedRead(path, max_bytes, false))
    }
}

impl TryFrom<BoundedSymlink<'_>> for Vec<u8> {
    type Error = io::Error;

    fn try_from(BoundedSymlink(path, max_bytes): BoundedSymlink<'_>) -> io::Result<Self> {
        Self::try_from(BoundedRead(path, max_bytes, true))
    }
}

impl TryFrom<BoundedSymlink<'_>> for String {
    type Error = io::Error;

    fn try_from(BoundedSymlink(path, max_bytes): BoundedSymlink<'_>) -> io::Result<Self> {
        Self::try_from(BoundedRead(path, max_bytes, true))
    }
}

impl TryFrom<BoundedSymlink<'_>> for Option<Vec<u8>> {
    type Error = io::Error;

    fn try_from(BoundedSymlink(path, max_bytes): BoundedSymlink<'_>) -> io::Result<Self> {
        Self::try_from(BoundedRead(path, max_bytes, true))
    }
}

impl TryFrom<BoundedSymlink<'_>> for Option<String> {
    type Error = io::Error;

    fn try_from(BoundedSymlink(path, max_bytes): BoundedSymlink<'_>) -> io::Result<Self> {
        Self::try_from(BoundedRead(path, max_bytes, true))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RegularFileSynced;

impl TryFrom<&Path> for RegularFileSynced {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = RegularOpenFlagsApplied::from((&mut options, false));
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path must be a regular file",
            ));
        }
        file.sync_all()?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = ParentDirSynced::try_from(parent)?;
        }
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DirectorySynced;

impl TryFrom<&Path> for DirectorySynced {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        ParentDirSynced::try_from(path)?;
        Ok(Self)
    }
}

pub struct FileLock(pub File);

impl TryFrom<&Path> for FileLock {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        let _ = RegularOpenFlagsApplied::from((&mut options, false));
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "lock path must be a regular file",
            ));
        }
        Ok(Self(file))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ExclusiveFileLock;

impl TryFrom<&File> for ExclusiveFileLock {
    type Error = TryLockError;

    fn try_from(file: &File) -> Result<Self, Self::Error> {
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self),
                Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Interrupted => {
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SharedFileLock;

impl TryFrom<&File> for SharedFileLock {
    type Error = TryLockError;

    fn try_from(file: &File) -> Result<Self, Self::Error> {
        loop {
            match file.try_lock_shared() {
                Ok(()) => return Ok(Self),
                Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Interrupted => {
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BlockingExclusiveFileLock;

impl TryFrom<&File> for BlockingExclusiveFileLock {
    type Error = io::Error;

    fn try_from(file: &File) -> io::Result<Self> {
        loop {
            match file.lock() {
                Ok(()) => return Ok(Self),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn bounded_file_enforces_size_limit_regular_file_and_symlink_policy() {
        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("ok.txt");
        fs::write(&regular, "hello").unwrap();
        assert_eq!(
            String::try_from(BoundedRegular(regular.as_path(), 5)).unwrap(),
            "hello"
        );
        assert_eq!(
            Vec::<u8>::try_from(BoundedRegular(regular.as_path(), 4))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            Option::<String>::try_from(BoundedRegular(&dir.path().join("missing.txt"), 16))
                .unwrap(),
            None
        );
        assert_eq!(
            Option::<String>::try_from(BoundedRegular(regular.as_path(), 16)).unwrap(),
            Some("hello".to_string())
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("link.txt");
            symlink(&regular, &link).unwrap();
            assert_eq!(
                Vec::<u8>::try_from(BoundedRegular(link.as_path(), 16))
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                String::try_from(BoundedSymlink(link.as_path(), 16)).unwrap(),
                "hello"
            );

            let fifo = dir.path().join("pipe.txt");
            let cname = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
            assert_eq!(
                Vec::<u8>::try_from(BoundedRegular(fifo.as_path(), 16))
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                Vec::<u8>::try_from(BoundedSymlink(fifo.as_path(), 16))
                    .unwrap_err()
                    .kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn file_lock_opens_regular_locks_exclusively_and_rejects_symlinks_and_fifos() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join("nested").join("state.lock");
        let first = FileLock::try_from(lock_path.as_path()).unwrap().0;
        ExclusiveFileLock::try_from(&first).unwrap();

        let second = FileLock::try_from(lock_path.as_path()).unwrap().0;
        assert!(matches!(
            ExclusiveFileLock::try_from(&second),
            Err(TryLockError::WouldBlock)
        ));
        assert!(matches!(
            SharedFileLock::try_from(&second),
            Err(TryLockError::WouldBlock)
        ));
        drop(first);
        BlockingExclusiveFileLock::try_from(&second).unwrap();

        #[cfg(unix)]
        {
            let target = dir.path().join("target");
            fs::write(&target, b"x").unwrap();
            let link = dir.path().join("link.lock");
            symlink(&target, &link).unwrap();
            assert!(FileLock::try_from(link.as_path()).is_err());

            let fifo = dir.path().join("pipe.lock");
            let cname = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
            assert!(FileLock::try_from(fifo.as_path()).is_err());
        }
    }
}
