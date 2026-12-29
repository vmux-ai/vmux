use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::platform::{ParentDirSynced, RegularOpenFlagsApplied};
use crate::storage::codec::FileCodecError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundedFile {
    path: PathBuf,
    max_bytes: u64,
}

impl BoundedFile {
    pub fn read_regular(path: impl AsRef<Path>, max_bytes: u64) -> io::Result<Vec<u8>> {
        Vec::try_from(BoundedRead(&Self::from((path.as_ref(), max_bytes)), false))
    }

    pub fn read_regular_to_string(path: impl AsRef<Path>, max_bytes: u64) -> io::Result<String> {
        String::try_from(BoundedRead(&Self::from((path.as_ref(), max_bytes)), false))
    }

    pub fn read_optional_regular(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> io::Result<Option<Vec<u8>>> {
        Option::<Vec<u8>>::try_from(BoundedRead(&Self::from((path.as_ref(), max_bytes)), false))
    }

    pub fn read_optional_regular_to_string(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> io::Result<Option<String>> {
        Option::<String>::try_from(BoundedRead(&Self::from((path.as_ref(), max_bytes)), false))
    }

    pub fn read_optional_following_symlinks_to_string(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> io::Result<Option<String>> {
        Option::<String>::try_from(BoundedRead(&Self::from((path.as_ref(), max_bytes)), true))
    }

    pub fn read_following_symlinks(path: impl AsRef<Path>, max_bytes: u64) -> io::Result<Vec<u8>> {
        Vec::try_from(BoundedRead(&Self::from((path.as_ref(), max_bytes)), true))
    }

    pub fn read_following_symlinks_to_string(
        path: impl AsRef<Path>,
        max_bytes: u64,
    ) -> io::Result<String> {
        String::try_from(BoundedRead(&Self::from((path.as_ref(), max_bytes)), true))
    }

    pub fn read_decoded<T, E>(
        path: impl AsRef<Path>,
        max_bytes: u64,
        decode: impl FnOnce(&[u8]) -> Result<T, E>,
    ) -> Result<T, FileCodecError<E>> {
        let bytes = Self::read_regular(path, max_bytes)?;
        decode(&bytes).map_err(FileCodecError::Decode)
    }

    pub fn read_optional_decoded<T, E>(
        path: impl AsRef<Path>,
        max_bytes: u64,
        decode: impl FnOnce(&[u8]) -> Result<T, E>,
    ) -> Result<Option<T>, FileCodecError<E>> {
        let Some(bytes) = Self::read_optional_regular(path, max_bytes)? else {
            return Ok(None);
        };
        decode(&bytes).map(Some).map_err(FileCodecError::Decode)
    }

    pub fn read_decoded_str<T, E>(
        path: impl AsRef<Path>,
        max_bytes: u64,
        decode: impl FnOnce(&str) -> Result<T, E>,
    ) -> Result<T, FileCodecError<E>> {
        let text = Self::read_regular_to_string(path, max_bytes)?;
        decode(&text).map_err(FileCodecError::Decode)
    }

    pub fn read_optional_decoded_str<T, E>(
        path: impl AsRef<Path>,
        max_bytes: u64,
        decode: impl FnOnce(&str) -> Result<T, E>,
    ) -> Result<Option<T>, FileCodecError<E>> {
        let Some(text) = Self::read_optional_regular_to_string(path, max_bytes)? else {
            return Ok(None);
        };
        decode(&text).map(Some).map_err(FileCodecError::Decode)
    }

    pub fn sync_regular(path: impl AsRef<Path>) -> io::Result<()> {
        let path = path.as_ref();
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
        Ok(())
    }

    pub fn sync_directory(path: impl AsRef<Path>) -> io::Result<()> {
        ParentDirSynced::try_from(path.as_ref()).map(|_| ())
    }
}

impl From<(&Path, u64)> for BoundedFile {
    fn from((path, max_bytes): (&Path, u64)) -> Self {
        Self {
            path: path.to_path_buf(),
            max_bytes,
        }
    }
}

struct BoundedRead<'a>(&'a BoundedFile, bool);

impl TryFrom<BoundedRead<'_>> for Vec<u8> {
    type Error = io::Error;

    fn try_from(BoundedRead(file, follow_symlinks): BoundedRead<'_>) -> io::Result<Self> {
        let path = file.path.as_path();
        let max_bytes = file.max_bytes;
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

pub struct FileLock(File);

impl FileLock {
    pub fn open_regular(path: impl AsRef<Path>) -> io::Result<File> {
        let path = path.as_ref();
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
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    use std::str;

    use super::*;

    #[test]
    fn bounded_file_enforces_size_limit_regular_file_and_symlink_policy() {
        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("ok.txt");
        fs::write(&regular, "hello").unwrap();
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
            symlink(&regular, &link).unwrap();
            assert_eq!(
                BoundedFile::read_regular(&link, 16).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
            assert_eq!(
                BoundedFile::read_following_symlinks_to_string(&link, 16).unwrap(),
                "hello"
            );

            let fifo = dir.path().join("pipe.txt");
            let cname = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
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
            fs::write(&target, b"x").unwrap();
            let link = dir.path().join("link.lock");
            symlink(&target, &link).unwrap();
            assert!(FileLock::open_regular(&link).is_err());

            let fifo = dir.path().join("pipe.lock");
            let cname = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);
            assert!(FileLock::open_regular(&fifo).is_err());
        }
    }

    #[derive(Debug, PartialEq, Eq, thiserror::Error)]
    #[error("decode failed: {0}")]
    struct FakeDecodeError(&'static str);

    #[test]
    fn bounded_file_decoded_helpers_roundtrip_handle_missing_corrupt_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.ron");
        let missing = dir.path().join("absent.ron");

        crate::AtomicFile::write(&file, b"version=42").unwrap();

        let parsed = BoundedFile::read_decoded(&file, 64, |bytes| {
            let text = str::from_utf8(bytes).map_err(|_| FakeDecodeError("utf8"))?;
            let raw = text
                .strip_prefix("version=")
                .ok_or(FakeDecodeError("prefix"))?;
            raw.parse::<u32>().map_err(|_| FakeDecodeError("number"))
        })
        .unwrap();
        assert_eq!(parsed, 42);

        let parsed_str = BoundedFile::read_decoded_str(&file, 64, |text| {
            let raw = text
                .strip_prefix("version=")
                .ok_or(FakeDecodeError("prefix"))?;
            raw.parse::<u32>().map_err(|_| FakeDecodeError("number"))
        })
        .unwrap();
        assert_eq!(parsed_str, 42);

        assert_eq!(
            BoundedFile::read_optional_decoded(&missing, 64, |_| Ok::<u32, FakeDecodeError>(0))
                .unwrap(),
            None
        );
        assert_eq!(
            BoundedFile::read_optional_decoded_str(&missing, 64, |_| {
                Ok::<u32, FakeDecodeError>(0)
            })
            .unwrap(),
            None
        );
        assert_eq!(
            BoundedFile::read_optional_decoded_str(&file, 64, |text| {
                text.strip_prefix("version=")
                    .ok_or(FakeDecodeError("prefix"))?
                    .parse::<u32>()
                    .map_err(|_| FakeDecodeError("number"))
            })
            .unwrap(),
            Some(42)
        );

        crate::AtomicFile::write(&file, b"corrupt-body").unwrap();
        let decode_err = BoundedFile::read_decoded_str(&file, 64, |text| {
            text.strip_prefix("version=")
                .ok_or(FakeDecodeError("prefix"))
                .map(str::to_string)
        })
        .unwrap_err();
        assert!(matches!(
            decode_err,
            FileCodecError::Decode(FakeDecodeError("prefix"))
        ));

        let size_err =
            BoundedFile::read_decoded(&file, 4, |_| Ok::<(), FakeDecodeError>(())).unwrap_err();
        assert!(matches!(
            size_err,
            FileCodecError::Io(ref error) if error.kind() == io::ErrorKind::InvalidData
        ));
    }
}
