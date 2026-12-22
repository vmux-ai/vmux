use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use super::ToolPlatform;
use super::unix::{Host as UnixHost, UnixPlatformHelper};

pub(crate) struct Host;

impl ToolPlatform for Host {
    fn apply_nonblock(options: &mut OpenOptions) {
        UnixHost::apply_nonblock(options);
    }

    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        UnixHost::apply_nofollow_nonblock(options);
    }

    fn file_device_and_inode(metadata: &Metadata) -> Result<(u64, u64), String> {
        UnixHost::file_device_and_inode(metadata)
    }

    fn move_exclusive(source: &Path, target: &Path) -> Result<(), String> {
        let source = UnixHost::c_name(source.as_os_str()).map_err(|error| error.to_string())?;
        let target = UnixHost::c_name(target.as_os_str()).map_err(|error| error.to_string())?;
        let result =
            unsafe { libc::renamex_np(source.as_ptr(), target.as_ptr(), libc::RENAME_EXCL) };
        if result != 0 {
            return Err(io::Error::last_os_error().to_string());
        }
        Ok(())
    }

    fn open_directory(path: &Path) -> io::Result<File> {
        UnixHost::open_directory(path)
    }

    fn open_child_directory(dir: &File, name: &OsStr, scoped: bool) -> io::Result<File> {
        UnixHost::open_child_directory(dir, name, scoped)
    }

    fn open_entry(dir: &File, name: &OsStr) -> io::Result<File> {
        UnixHost::open_entry_with_flags(
            dir,
            name,
            libc::O_RDONLY | libc::O_SYMLINK | libc::O_NONBLOCK | libc::O_CLOEXEC,
        )
    }

    fn create_private_subdir(dir: &File, name: &OsStr) -> io::Result<()> {
        UnixHost::create_private_subdir(dir, name)
    }

    fn rename_exclusive_at(
        dir: &File,
        name: &OsStr,
        target: &File,
        destination: &OsStr,
    ) -> io::Result<()> {
        let name = UnixHost::c_name(name)?;
        let destination = UnixHost::c_name(destination)?;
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
        Ok(())
    }

    fn unlink_at(dir: &File, name: &OsStr, directory: bool) -> io::Result<()> {
        UnixHost::unlink_at(dir, name, directory)
    }

    fn read_link_at(dir: &File, name: &OsStr) -> io::Result<PathBuf> {
        UnixHost::read_link_at(dir, name)
    }

    fn directory_location(dir: &File) -> io::Result<PathBuf> {
        let mut bytes = vec![0u8; libc::PATH_MAX as usize];
        if unsafe { libc::fcntl(dir.as_raw_fd(), libc::F_GETPATH, bytes.as_mut_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let length = bytes
            .iter()
            .position(|byte| *byte == 0)
            .ok_or_else(|| io::Error::other("native directory path exceeds limit"))?;
        bytes.truncate(length);
        Ok(PathBuf::from(OsString::from_vec(bytes)))
    }

    fn same_file(left: &File, right: &File) -> io::Result<bool> {
        UnixHost::same_file(left, right)
    }

    fn symlink_at(dir: &File, source: &Path, name: &OsStr) -> io::Result<()> {
        UnixHost::symlink_at(dir, source, name)
    }
}
