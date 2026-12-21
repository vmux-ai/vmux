use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
pub(crate) use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;

pub(crate) trait ToolPlatform {
    fn apply_nonblock(options: &mut OpenOptions);

    fn apply_nofollow_nonblock(options: &mut OpenOptions);

    fn file_device_and_inode(metadata: &Metadata) -> Result<(u64, u64), String>;

    fn move_exclusive(source: &Path, target: &Path) -> Result<(), String>;

    fn open_directory(path: &Path) -> io::Result<File>;

    fn open_child_directory(dir: &File, name: &OsStr, scoped: bool) -> io::Result<File>;

    fn open_entry(dir: &File, name: &OsStr) -> io::Result<File>;

    fn create_private_subdir(dir: &File, name: &OsStr) -> io::Result<()>;

    fn rename_exclusive_at(
        dir: &File,
        name: &OsStr,
        target: &File,
        destination: &OsStr,
    ) -> io::Result<()>;

    fn unlink_at(dir: &File, name: &OsStr, directory: bool) -> io::Result<()>;

    fn read_link_at(dir: &File, name: &OsStr) -> io::Result<PathBuf>;

    fn directory_location(dir: &File) -> io::Result<PathBuf>;

    fn same_file(left: &File, right: &File) -> io::Result<bool>;

    fn symlink_at(dir: &File, source: &Path, name: &OsStr) -> io::Result<()>;
}
