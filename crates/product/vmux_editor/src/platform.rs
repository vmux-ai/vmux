use std::fs::{self, DirEntry, Metadata};
use std::io::{self, ErrorKind};
use std::path::Path;
use std::process::Command;
use std::time::SystemTime;

use vmux_path::{AtomicPublication, BoundedRegular, BoundedSymlink};

#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) use fallback::PlatformEditorPlugin;
#[cfg(unix)]
pub(crate) use unix::PlatformEditorPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::PlatformEditorPlugin;

use crate::host::edit::command::EditCommand;

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) struct ExternalOpenCommand(pub(crate) Command);

#[derive(Clone, Copy)]
pub(crate) struct NativeVideoSupport(pub(crate) bool);

pub(crate) struct VimDesktopShortcut(pub(crate) Option<Vec<EditCommand>>);

pub(crate) struct VscodePlatformChord(pub(crate) Option<Vec<EditCommand>>);

pub(crate) struct BoundedRegularFile(pub(crate) Option<Vec<u8>>);

impl<P: AsRef<Path>> TryFrom<(P, u64)> for BoundedRegularFile {
    type Error = io::Error;

    fn try_from((path, max_bytes): (P, u64)) -> io::Result<Self> {
        match Vec::<u8>::try_from(BoundedSymlink(path.as_ref(), max_bytes)) {
            Ok(bytes) => Ok(Self(Some(bytes))),
            Err(error) if error.kind() == ErrorKind::InvalidData => Ok(Self(None)),
            Err(error) => Err(error),
        }
    }
}

#[derive(serde::Serialize)]
pub(crate) struct BoundedUtf8File(pub(crate) String);

impl<P: AsRef<Path>> TryFrom<(P, u64)> for BoundedUtf8File {
    type Error = io::Error;

    fn try_from((path, max_bytes): (P, u64)) -> io::Result<Self> {
        String::try_from(BoundedSymlink(path.as_ref(), max_bytes)).map(Self)
    }
}

pub(crate) struct BoundedRegularUtf8File(pub(crate) String);

impl<P: AsRef<Path>> TryFrom<(P, u64)> for BoundedRegularUtf8File {
    type Error = io::Error;

    fn try_from((path, max_bytes): (P, u64)) -> io::Result<Self> {
        String::try_from(BoundedRegular(path.as_ref(), max_bytes)).map(Self)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct WrittenFile(pub(crate) ());

impl<P: AsRef<Path>, B: AsRef<[u8]>> TryFrom<(P, B)> for WrittenFile {
    type Error = io::Error;

    fn try_from((path, contents): (P, B)) -> io::Result<Self> {
        AtomicPublication::from((path.as_ref(), contents.as_ref()))
            .result
            .map(Self)
    }
}

pub(crate) struct DirectoryEntries(pub(crate) Vec<io::Result<DirEntry>>);

impl TryFrom<&Path> for DirectoryEntries {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        Ok(Self(fs::read_dir(path)?.collect()))
    }
}

pub(crate) struct FileMetadata(pub(crate) Metadata);

impl TryFrom<&Path> for FileMetadata {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::metadata(path).map(Self)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FileModifiedAt(pub(crate) Option<SystemTime>);

impl From<&Path> for FileModifiedAt {
    fn from(path: &Path) -> Self {
        Self(
            FileMetadata::try_from(path)
                .ok()
                .and_then(|meta| meta.0.modified().ok()),
        )
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn bounded_reads_reject_fifo_symlink_and_oversized_files() {
        let dir = vmux_test::TempDir::new("vmux-ed-src-platform").unwrap();
        let fifo = dir.path().join("pipe.txt");
        let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(BoundedUtf8File::try_from((&fifo, 1024)).is_err());
        assert!(BoundedRegularUtf8File::try_from((&fifo, 1024)).is_err());

        let regular = dir.path().join("ok.txt");
        fs::write(&regular, "hello").unwrap();
        let link = dir.path().join("link.txt");
        symlink(&regular, &link).unwrap();
        assert!(BoundedRegularUtf8File::try_from((&link, 1024)).is_err());
        assert!(BoundedUtf8File::try_from((&regular, 4)).is_err());
        assert!(BoundedRegularUtf8File::try_from((&regular, 4)).is_err());
        assert_eq!(
            BoundedRegularUtf8File::try_from((&regular, 5)).unwrap().0,
            "hello"
        );
    }
}
