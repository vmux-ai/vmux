use std::ffi::{CString, OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use super::ToolPlatform;

pub(crate) struct Host;

pub(super) trait UnixPlatformHelper {
    fn c_name(name: &OsStr) -> io::Result<CString>;

    fn retry_open(call: impl FnMut() -> libc::c_int) -> io::Result<libc::c_int>;

    fn open_entry_with_flags(dir: &File, name: &OsStr, flags: libc::c_int) -> io::Result<File>;
}

impl UnixPlatformHelper for Host {
    fn c_name(name: &OsStr) -> io::Result<CString> {
        CString::new(name.as_bytes()).map_err(io::Error::other)
    }

    fn retry_open(mut call: impl FnMut() -> libc::c_int) -> io::Result<libc::c_int> {
        loop {
            let fd = call();
            if fd >= 0 {
                return Ok(fd);
            }
            let error = io::Error::last_os_error();
            if error.kind() != ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    fn open_entry_with_flags(dir: &File, name: &OsStr, flags: libc::c_int) -> io::Result<File> {
        let name = Self::c_name(name)?;
        let fd =
            Self::retry_open(|| unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) })?;
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}

impl ToolPlatform for Host {
    fn apply_nonblock(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK);
    }

    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    fn file_device_and_inode(metadata: &Metadata) -> Result<(u64, u64), String> {
        Ok((metadata.dev(), metadata.ino()))
    }

    fn move_exclusive(_source: &Path, _target: &Path) -> Result<(), String> {
        Err("exclusive native moves are unsupported on this platform".into())
    }

    fn open_directory(path: &Path) -> io::Result<File> {
        let path = Self::c_name(path.as_os_str())?;
        let fd = Self::retry_open(|| unsafe {
            libc::open(
                path.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        })?;
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    fn open_child_directory(dir: &File, name: &OsStr, scoped: bool) -> io::Result<File> {
        let name = Self::c_name(name)?;
        let flags = libc::O_RDONLY
            | libc::O_DIRECTORY
            | libc::O_CLOEXEC
            | if scoped { libc::O_NOFOLLOW } else { 0 };
        let fd =
            Self::retry_open(|| unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) })?;
        Ok(unsafe { File::from_raw_fd(fd) })
    }

    fn open_entry(_dir: &File, _name: &OsStr) -> io::Result<File> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }

    fn create_private_subdir(dir: &File, name: &OsStr) -> io::Result<()> {
        let encoded = Self::c_name(name)?;
        if unsafe { libc::mkdirat(dir.as_raw_fd(), encoded.as_ptr(), 0o700) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn rename_exclusive_at(
        _dir: &File,
        _name: &OsStr,
        _target: &File,
        _destination: &OsStr,
    ) -> io::Result<()> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }

    fn unlink_at(dir: &File, name: &OsStr, directory: bool) -> io::Result<()> {
        let name = Self::c_name(name)?;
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
        Ok(())
    }

    fn read_link_at(dir: &File, name: &OsStr) -> io::Result<PathBuf> {
        let name = Self::c_name(name)?;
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
        Ok(PathBuf::from(OsString::from_vec(bytes)))
    }

    fn directory_location(_dir: &File) -> io::Result<PathBuf> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }

    fn same_file(left: &File, right: &File) -> io::Result<bool> {
        let left = left.metadata()?;
        let right = right.metadata()?;
        Ok(left.dev() == right.dev() && left.ino() == right.ino())
    }

    fn symlink_at(dir: &File, source: &Path, name: &OsStr) -> io::Result<()> {
        let source = Self::c_name(source.as_os_str())?;
        let name = Self::c_name(name)?;
        if unsafe { libc::symlinkat(source.as_ptr(), dir.as_raw_fd(), name.as_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}
