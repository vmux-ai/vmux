use std::ffi::{CString, OsStr};
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use super::{DirectoryLocation, ExclusiveMove, ExclusiveRenameAt, OpenedEntry};

impl TryFrom<(&Path, &Path)> for ExclusiveMove {
    type Error = String;

    fn try_from((source, target): (&Path, &Path)) -> Result<Self, Self::Error> {
        let source =
            CString::new(source.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
        let target =
            CString::new(target.as_os_str().as_bytes()).map_err(|error| error.to_string())?;
        let result = unsafe {
            libc::renameat2(
                libc::AT_FDCWD,
                source.as_ptr(),
                libc::AT_FDCWD,
                target.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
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
        let flags = libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC;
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
            libc::renameat2(
                dir.as_raw_fd(),
                name.as_ptr(),
                target.as_raw_fd(),
                destination.as_ptr(),
                libc::RENAME_NOREPLACE,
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
        fs::read_link(format!("/proc/self/fd/{}", dir.as_raw_fd())).map(Self)
    }
}
