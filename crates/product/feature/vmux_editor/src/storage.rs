use std::fs::{self, Metadata, OpenOptions, ReadDir};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::platform::{EditorPlatform, Host};

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let target = Self(path.as_ref().to_path_buf());
        fs::metadata(&target.0)
    }

    pub(crate) fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let target = Self(path.as_ref().to_path_buf());
        fs::symlink_metadata(&target.0)
    }

    pub(crate) fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
        let target = Self(path.as_ref().to_path_buf());
        fs::canonicalize(&target.0)
    }

    pub(crate) fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
        let target = Self(path.as_ref().to_path_buf());
        fs::read_dir(&target.0)
    }

    pub(crate) fn read_bounded_nonblock(
        path: impl AsRef<Path>,
        maximum: u64,
    ) -> io::Result<Vec<u8>> {
        let target = Self(path.as_ref().to_path_buf());
        let mut options = OpenOptions::new();
        options.read(true);
        Host::apply_nonblock(&mut options);
        let file = options.open(&target.0)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "not a regular file",
            ));
        }
        let mut bytes = Vec::new();
        file.take(maximum.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > maximum {
            return Err(io::Error::other(format!(
                "file too large (max {maximum} bytes)"
            )));
        }
        Ok(bytes)
    }

    pub(crate) fn command(program: impl AsRef<Path>) -> Command {
        let target = Self(program.as_ref().to_path_buf());
        Command::new(&target.0)
    }
}
