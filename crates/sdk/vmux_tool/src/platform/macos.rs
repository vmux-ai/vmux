use std::ffi::{CString, OsStr, OsString};
use std::fs::File;
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use super::{DirectoryLocation, ExclusiveMove, ExclusiveRenameAt, OpenedEntry};

impl TryFrom<(&Path, &Path)> for ExclusiveMove {
    type Error = String;

    fn try_from((source, target): (&Path, &Path)) -> Result<Self, Self::Error> {
        let source =
            CString::new(source.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
        let target =
            CString::new(target.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
        let result =
            unsafe { libc::renamex_np(source.as_ptr(), target.as_ptr(), libc::RENAME_EXCL) };
        if result != 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(Self(()))
    }
}

impl TryFrom<(&File, &OsStr)> for OpenedEntry {
    type Error = io::Error;

    fn try_from((dir, name): (&File, &OsStr)) -> io::Result<Self> {
        let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
        let flags = libc::O_RDONLY | libc::O_SYMLINK | libc::O_NONBLOCK | libc::O_CLOEXEC;
        let fd = loop {
            let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) };
            if fd >= 0 {
                break fd;
            }
            let error = io::Error::last_os_error();
            if error.kind() != ErrorKind::Interrupted {
                return Err(error);
            }
        };
        Ok(Self(unsafe { File::from_raw_fd(fd) }))
    }
}

impl TryFrom<(&File, &OsStr, &File, &OsStr)> for ExclusiveRenameAt {
    type Error = io::Error;

    fn try_from(
        (dir, name, target, destination): (&File, &OsStr, &File, &OsStr),
    ) -> io::Result<Self> {
        let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
        let destination = CString::new(destination.as_bytes()).map_err(io::Error::other)?;
        let result = unsafe {
            libc::renameatx_np(
                dir.as_raw_fd(),
                name.as_ptr(),
                target.as_raw_fd(),
                destination.as_ptr(),
                libc::RENAME_EXCL,
            )
        };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(()))
    }
}

impl TryFrom<&File> for DirectoryLocation {
    type Error = io::Error;

    fn try_from(dir: &File) -> io::Result<Self> {
        let mut bytes = vec![0u8; libc::PATH_MAX as usize];
        if unsafe { libc::fcntl(dir.as_raw_fd(), libc::F_GETPATH, bytes.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let length = bytes
            .iter()
            .position(|byte| *byte == 0)
            .ok_or_else(|| io::Error::other("native directory path exceeds limit"))?;
        bytes.truncate(length);
        Ok(Self(PathBuf::from(OsString::from_vec(bytes))))
    }
}
