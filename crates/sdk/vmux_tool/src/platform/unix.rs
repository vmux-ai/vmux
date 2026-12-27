use std::ffi::{CString, OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use super::{
    DeviceInode, LinkTargetAt, NofollowNonblockApplied, NonblockApplied, OpenedChildDirectory,
    OpenedDirectory, PrivateSubdirCreated, SameFile, SymlinkedAt, UnlinkedAt,
};
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
use super::{DirectoryLocation, ExclusiveMove, ExclusiveRenameAt, OpenedEntry};

impl From<&mut OpenOptions> for NonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NONBLOCK);
        Self(())
    }
}

impl From<&mut OpenOptions> for NofollowNonblockApplied {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

impl TryFrom<&Metadata> for DeviceInode {
    type Error = String;

    fn try_from(metadata: &Metadata) -> Result<Self, Self::Error> {
        Ok(Self((metadata.dev(), metadata.ino())))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl TryFrom<(&Path, &Path)> for ExclusiveMove {
    type Error = String;

    fn try_from((_source, _target): (&Path, &Path)) -> Result<Self, Self::Error> {
        Err("exclusive native moves are unsupported on this platform".into())
    }
}

impl TryFrom<&Path> for OpenedDirectory {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let path = CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)?;
        let fd = loop {
            let fd = unsafe {
                libc::open(
                    path.as_ptr(),
                    libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
                )
            };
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

impl TryFrom<(&File, &OsStr, bool)> for OpenedChildDirectory {
    type Error = io::Error;

    fn try_from((dir, name, scoped): (&File, &OsStr, bool)) -> io::Result<Self> {
        let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
        let flags = libc::O_RDONLY
            | libc::O_DIRECTORY
            | libc::O_CLOEXEC
            | if scoped { libc::O_NOFOLLOW } else { 0 };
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

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl TryFrom<(&File, &OsStr)> for OpenedEntry {
    type Error = io::Error;

    fn try_from((_dir, _name): (&File, &OsStr)) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &OsStr)> for PrivateSubdirCreated {
    type Error = io::Error;

    fn try_from((dir, name): (&File, &OsStr)) -> io::Result<Self> {
        let encoded = CString::new(name.as_bytes()).map_err(io::Error::other)?;
        if unsafe { libc::mkdirat(dir.as_raw_fd(), encoded.as_ptr(), 0o700) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(()))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl TryFrom<(&File, &OsStr, &File, &OsStr)> for ExclusiveRenameAt {
    type Error = io::Error;

    fn try_from(
        (_dir, _name, _target, _destination): (&File, &OsStr, &File, &OsStr),
    ) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &OsStr, bool)> for UnlinkedAt {
    type Error = io::Error;

    fn try_from((dir, name, directory): (&File, &OsStr, bool)) -> io::Result<Self> {
        let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
        if unsafe {
            libc::unlinkat(
                dir.as_raw_fd(),
                name.as_ptr(),
                if directory { libc::AT_REMOVEDIR } else { 0 },
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(()))
    }
}

impl TryFrom<(&File, &OsStr)> for LinkTargetAt {
    type Error = io::Error;

    fn try_from((dir, name): (&File, &OsStr)) -> io::Result<Self> {
        let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
        let mut bytes = vec![0u8; 8192];
        let length = unsafe {
            libc::readlinkat(
                dir.as_raw_fd(),
                name.as_ptr(),
                bytes.as_mut_ptr().cast(),
                bytes.len(),
            )
        };
        if length < 0 {
            return Err(io::Error::last_os_error());
        }
        if length as usize == bytes.len() {
            return Err(io::Error::other("native link exceeds8192 bytes"));
        }
        bytes.truncate(length as usize);
        Ok(Self(PathBuf::from(OsString::from_vec(bytes))))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
impl TryFrom<&File> for DirectoryLocation {
    type Error = io::Error;

    fn try_from(_dir: &File) -> io::Result<Self> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}

impl TryFrom<(&File, &File)> for SameFile {
    type Error = io::Error;

    fn try_from((left, right): (&File, &File)) -> io::Result<Self> {
        let left = left.metadata()?;
        let right = right.metadata()?;
        Ok(Self(left.dev() == right.dev() && left.ino() == right.ino()))
    }
}

impl TryFrom<(&File, &Path, &OsStr)> for SymlinkedAt {
    type Error = io::Error;

    fn try_from((dir, source, name): (&File, &Path, &OsStr)) -> io::Result<Self> {
        let source = CString::new(source.as_os_str().as_bytes()).map_err(io::Error::other)?;
        let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
        if unsafe { libc::symlinkat(source.as_ptr(), dir.as_raw_fd(), name.as_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(()))
    }
}
