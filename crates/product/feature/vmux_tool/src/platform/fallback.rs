use std::ffi::OsStr;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use super::ToolPlatform;

pub(crate) struct Host;

impl ToolPlatform for Host {
    fn apply_nonblock(_options: &mut OpenOptions) {}

    fn apply_nofollow_nonblock(_options: &mut OpenOptions) {}

    fn file_device_and_inode(_metadata: &Metadata) -> Result<(u64, u64), String> {
        Err("native file identity is unsupported on this platform".into())
    }

    fn move_exclusive(_source: &Path, _target: &Path) -> Result<(), String> {
        Err("exclusive native moves are unsupported on this platform".into())
    }

    fn open_directory(_path: &Path) -> io::Result<File> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }

    fn open_child_directory(_dir: &File, _name: &OsStr, _scoped: bool) -> io::Result<File> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }

    fn open_entry(_dir: &File, _name: &OsStr) -> io::Result<File> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }

    fn create_private_subdir(_dir: &File, _name: &OsStr) -> io::Result<()> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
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

    fn unlink_at(_dir: &File, _name: &OsStr, _directory: bool) -> io::Result<()> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }

    fn read_link_at(_dir: &File, _name: &OsStr) -> io::Result<PathBuf> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }

    fn directory_location(_dir: &File) -> io::Result<PathBuf> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }

    fn same_file(_left: &File, _right: &File) -> io::Result<bool> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }

    fn symlink_at(_dir: &File, _source: &Path, _name: &OsStr) -> io::Result<()> {
        Err(io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        ))
    }
}
