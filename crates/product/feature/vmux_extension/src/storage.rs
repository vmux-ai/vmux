use std::fs::{self, ReadDir};
#[cfg(feature = "host")]
use std::io;
use std::path::{Path, PathBuf};

#[cfg(feature = "host")]
use vmux_path::AtomicFile;

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> Result<(), String> {
        let target = Self(path.as_ref().to_path_buf());
        fs::create_dir_all(&target.0).map_err(|error| error.to_string())
    }

    pub(crate) fn remove_dir_all(path: impl AsRef<Path>) -> Result<(), String> {
        let target = Self(path.as_ref().to_path_buf());
        fs::remove_dir_all(&target.0).map_err(|error| error.to_string())
    }

    #[cfg(feature = "host")]
    pub(crate) fn remove_dir_all_if_exists(path: impl AsRef<Path>) -> Result<(), String> {
        let target = Self(path.as_ref().to_path_buf());
        match fs::remove_dir_all(&target.0) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    pub(crate) fn remove_file(path: impl AsRef<Path>) -> Result<(), String> {
        let target = Self(path.as_ref().to_path_buf());
        fs::remove_file(&target.0).map_err(|error| error.to_string())
    }

    pub(crate) fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> Result<(), String> {
        let source = Self(from.as_ref().to_path_buf());
        fs::rename(&source.0, to).map_err(|error| error.to_string())
    }

    pub(crate) fn copy_tree(
        source: impl AsRef<Path>,
        destination: impl AsRef<Path>,
        kind: &str,
    ) -> Result<(), String> {
        let destination = destination.as_ref();
        Self::create_dir_all(destination)?;
        for entry in Self::read_dir(source)? {
            let entry = entry.map_err(|error| error.to_string())?;
            let file_type = entry.file_type().map_err(|error| error.to_string())?;
            let target = destination.join(entry.file_name());
            if file_type.is_dir() {
                Self::copy_tree(entry.path(), &target, kind)?;
            } else if file_type.is_file() {
                fs::copy(entry.path(), target).map_err(|error| error.to_string())?;
            } else {
                return Err(format!(
                    "unsupported {kind} entry: {}",
                    entry.path().display()
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn read_dir(path: impl AsRef<Path>) -> Result<ReadDir, String> {
        let target = Self(path.as_ref().to_path_buf());
        fs::read_dir(&target.0).map_err(|error| error.to_string())
    }
}

#[cfg(feature = "host")]
pub(crate) struct RegularAtomicWrite<'a> {
    pub(crate) path: &'a Path,
    pub(crate) contents: &'a [u8],
}

#[cfg(feature = "host")]
impl TryFrom<RegularAtomicWrite<'_>> for () {
    type Error = String;

    fn try_from(write: RegularAtomicWrite<'_>) -> Result<Self, Self::Error> {
        match fs::symlink_metadata(write.path) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_file() => {
                return Err("extension path must be a regular file".into());
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        AtomicFile::write(write.path, write.contents).map_err(|error| error.to_string())
    }
}
