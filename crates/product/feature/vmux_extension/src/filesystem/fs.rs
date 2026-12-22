use std::fs::{self, DirEntry};
use std::io;
use std::path::Path;

#[cfg(feature = "host")]
use vmux_path::AtomicFile;

pub(crate) trait ExtensionPath {
    fn create_dir_all(&self) -> Result<(), String>;

    fn remove_file(&self) -> Result<(), String>;

    fn remove_dir_all(&self) -> Result<(), String>;

    #[cfg(feature = "host")]
    fn remove_dir_all_if_exists(&self) -> Result<(), String>;

    fn rename_to(&self, to: impl AsRef<Path>) -> Result<(), String>;

    fn copy_to(&self, to: impl AsRef<Path>) -> Result<u64, String>;

    fn read_dir_entries(&self) -> Result<Vec<io::Result<DirEntry>>, String>;

    #[cfg(feature = "host")]
    fn write_regular_atomic(&self, contents: impl AsRef<[u8]>) -> Result<(), String>;
}

impl ExtensionPath for Path {
    fn create_dir_all(&self) -> Result<(), String> {
        fs::create_dir_all(self).map_err(|error| error.to_string())
    }

    fn remove_file(&self) -> Result<(), String> {
        fs::remove_file(self).map_err(|error| error.to_string())
    }

    fn remove_dir_all(&self) -> Result<(), String> {
        fs::remove_dir_all(self).map_err(|error| error.to_string())
    }

    #[cfg(feature = "host")]
    fn remove_dir_all_if_exists(&self) -> Result<(), String> {
        match fs::remove_dir_all(self) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn rename_to(&self, to: impl AsRef<Path>) -> Result<(), String> {
        fs::rename(self, to).map_err(|error| error.to_string())
    }

    fn copy_to(&self, to: impl AsRef<Path>) -> Result<u64, String> {
        fs::copy(self, to).map_err(|error| error.to_string())
    }

    fn read_dir_entries(&self) -> Result<Vec<io::Result<DirEntry>>, String> {
        fs::read_dir(self)
            .map(|entries| entries.collect())
            .map_err(|error| error.to_string())
    }

    #[cfg(feature = "host")]
    fn write_regular_atomic(&self, contents: impl AsRef<[u8]>) -> Result<(), String> {
        match fs::symlink_metadata(self) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_file() => {
                return Err("extension path must be a regular file".into());
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        AtomicFile::write(self, contents.as_ref()).map_err(|error| error.to_string())
    }
}
