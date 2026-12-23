use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::platform::{Host, PathPlatform};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundedFile {
    path: PathBuf,
    max_bytes: u64,
}

impl BoundedFile {
    pub fn read_regular(path: impl AsRef<Path>, max_bytes: u64) -> io::Result<Vec<u8>> {
        Self::at(path, max_bytes).reader().read_bytes(false)
    }

    pub fn read_regular_to_string(path: impl AsRef<Path>, max_bytes: u64) -> io::Result<String> {
        Self::at(path, max_bytes).reader().read_utf8(false)
    }

    pub fn read_optional_regular(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> io::Result<Option<Vec<u8>>> {
        Self::at(path, max_bytes)
            .reader()
            .read_optional_bytes(false)
    }

    pub fn read_optional_regular_to_string(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> io::Result<Option<String>> {
        Self::at(path, max_bytes).reader().read_optional_utf8(false)
    }

    pub fn read_optional_following_symlinks_to_string(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> io::Result<Option<String>> {
        Self::at(path, max_bytes).reader().read_optional_utf8(true)
    }

    pub fn read_following_symlinks(path: impl AsRef<Path>, max_bytes: u64) -> io::Result<Vec<u8>> {
        Self::at(path, max_bytes).reader().read_bytes(true)
    }

    pub fn read_following_symlinks_to_string(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> io::Result<String> {
        Self::at(path, max_bytes).reader().read_utf8(true)
    }

    pub fn sync_regular(path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
        let mut options = OpenOptions::new();
        options.read(true);
        Host::apply_regular_open_flags(&mut options, false);
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path must be a regular file",
            ));
        }
        file.sync_all()?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            Host::sync_parent_dir(parent)?;
        }
        Ok(())
    }

    pub fn sync_directory(path: impl AsRef<Path>) -> io::Result<()> {
        Host::sync_parent_dir(path.as_ref())
    }

    fn at(path: impl AsRef<Path>, max_bytes: u64) -> Self {
        Self {
            path: path.as_ref().to_path_buf(),
            max_bytes,
        }
    }

    fn reader(&self) -> BoundedReader<'_> {
        BoundedReader {
            path: &self.path,
            max_bytes: self.max_bytes,
        }
    }
}

struct BoundedReader<'a> {
    path: &'a Path,
    max_bytes: u64,
}

impl BoundedReader<'_> {
    fn read_utf8(&self, follow_symlinks: bool) -> io::Result<String> {
        String::from_utf8(self.read_bytes(follow_symlinks)?)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    fn read_optional_bytes(&self, follow_symlinks: bool) -> io::Result<Option<Vec<u8>>> {
        match self.read_bytes(follow_symlinks) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn read_optional_utf8(&self, follow_symlinks: bool) -> io::Result<Option<String>> {
        self.read_optional_bytes(follow_symlinks)?
            .map(|bytes| {
                String::from_utf8(bytes)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
            })
            .transpose()
    }

    fn read_bytes(&self, follow_symlinks: bool) -> io::Result<Vec<u8>> {
        if !follow_symlinks {
            let pre_meta = std::fs::symlink_metadata(self.path)?;
            if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "path must be a regular file",
                ));
            }
            if pre_meta.len() > self.max_bytes {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "file exceeds size limit",
                ));
            }
        }
        let mut options = OpenOptions::new();
        options.read(true);
        Host::apply_regular_open_flags(&mut options, follow_symlinks);
        let file = options.open(self.path)?;
        let metadata = file.metadata()?;
        if !metadata.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path must be a regular file",
            ));
        }
        if metadata.len() > self.max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(self.max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > self.max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        Ok(bytes)
    }
}

pub struct FileLock(File);

impl FileLock {
    pub fn open_regular(path: impl AsRef<Path>) -> io::Result<File> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).read(true).write(true);
        Host::apply_regular_open_flags(&mut options, false);
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "lock path must be a regular file",
            ));
        }
        Ok(Self(file).0)
    }

    pub fn try_lock_exclusive(file: &File) -> Result<(), TryLockError> {
        loop {
            match file.try_lock() {
                Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Interrupted => {
                    continue;
                }
                result => return result,
            }
        }
    }

    pub fn try_lock_shared(file: &File) -> Result<(), TryLockError> {
        loop {
            match file.try_lock_shared() {
                Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Interrupted => {
                    continue;
                }
                result => return result,
            }
        }
    }

    pub fn lock_exclusive(file: &File) -> io::Result<()> {
        loop {
            match file.lock() {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                result => return result,
            }
        }
    }

    pub fn lock_shared(file: &File) -> io::Result<()> {
        loop {
            match file.lock_shared() {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                result => return result,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_file_enforces_size_limit_regular_file_and_symlink_policy() {
        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("ok.txt");
        std::fs::write(&regular, "hello").unwrap();
        assert_eq!(
            BoundedFile::read_regular_to_string(&regular, 5).unwrap(),
            "hello"
        );
        assert_eq!(
            BoundedFile::read_regular(&regular, 4).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            BoundedFile::read_optional_regular_to_string(dir.path().join("missing.txt"), 16)
                .unwrap(),
            None
        );
        assert_eq!(
            BoundedFile::read_optional_regular_to_string(&regular, 16).unwrap(),
            Some("hello".to_string())
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("link.txt");
            std::os::unix::fs::symlink(&regular, &link).unwrap();
            assert_eq!(
                BoundedFile::read_regular(&link, 16).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                BoundedFile::read_following_symlinks_to_string(&link, 16).unwrap(),
                "hello"
            );

            let fifo = dir.path().join("pipe.txt");
            let cname = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
            assert_eq!(
                BoundedFile::read_regular(&fifo, 16).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                BoundedFile::read_following_symlinks(&fifo, 16)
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
        let first = FileLock::open_regular(&lock_path).unwrap();
        FileLock::try_lock_exclusive(&first).unwrap();

        let second = FileLock::open_regular(&lock_path).unwrap();
        assert!(matches!(
            FileLock::try_lock_exclusive(&second),
            Err(TryLockError::WouldBlock)
        ));
        assert!(matches!(
            FileLock::try_lock_shared(&second),
            Err(TryLockError::WouldBlock)
        ));
        drop(first);
        FileLock::lock_exclusive(&second).unwrap();

        #[cfg(unix)]
        {
            let target = dir.path().join("target");
            std::fs::write(&target, b"x").unwrap();
            let link = dir.path().join("link.lock");
            std::os::unix::fs::symlink(&target, &link).unwrap();
            assert!(FileLock::open_regular(&link).is_err());

            let fifo = dir.path().join("pipe.lock");
            let cname = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
            assert!(FileLock::open_regular(&fifo).is_err());
        }
    }
}
