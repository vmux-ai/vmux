use std::fs;
#[cfg(any(feature = "host", feature = "service"))]
use std::fs::ReadDir;
#[cfg(feature = "host")]
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
#[cfg(feature = "host")]
use std::process::{Child, Command, Stdio};

#[cfg(feature = "host")]
use crate::platform::RegularReadonlyFlags;

pub(crate) struct LocalFs(PathBuf);

impl LocalFs {
    #[cfg(feature = "host")]
    pub(crate) fn rename(from: impl AsRef<Path>, to: impl AsRef<Path>) -> io::Result<()> {
        let source = Self(from.as_ref().to_path_buf());
        fs::rename(&source.0, to)
    }

    #[cfg(feature = "host")]
    pub(crate) fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
        let target = Self(path.as_ref().to_path_buf());
        fs::canonicalize(&target.0)
    }

    #[cfg(any(feature = "host", feature = "service"))]
    pub(crate) fn read_dir(path: impl AsRef<Path>) -> io::Result<ReadDir> {
        let target = Self(path.as_ref().to_path_buf());
        fs::read_dir(&target.0)
    }

    #[cfg(feature = "host")]
    pub(crate) fn metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
        let target = Self(path.as_ref().to_path_buf());
        fs::metadata(&target.0)
    }

    #[cfg(feature = "host")]
    pub(crate) fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
        let target = Self(path.as_ref().to_path_buf());
        fs::create_dir_all(&target.0)
    }

    #[cfg(feature = "host")]
    pub(crate) fn open_read(path: &Path) -> io::Result<File> {
        let target = Self(path.to_path_buf());
        OpenOptions::new().read(true).open(&target.0)
    }

    #[cfg(feature = "host")]
    pub(crate) fn open_read_with_metadata(
        path: impl AsRef<Path>,
    ) -> Result<(File, Metadata), String> {
        let file = Self::open_read(path.as_ref()).map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        Ok((file, metadata))
    }

    #[cfg(feature = "host")]
    pub(crate) fn open_regular_readonly(path: impl AsRef<Path>) -> Result<Option<File>, String> {
        let target = Self(path.as_ref().to_path_buf());
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = RegularReadonlyFlags::from(&mut options);
        let file = match options.open(&target.0) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        if !file
            .metadata()
            .map_err(|error| error.to_string())?
            .file_type()
            .is_file()
        {
            return Err("path must be a regular file".into());
        }
        Ok(Some(file))
    }

    #[cfg(feature = "host")]
    pub(crate) fn spawn_piped(program: &Path, args: &[&str]) -> io::Result<Child> {
        let target = Self(program.to_path_buf());
        Command::new(&target.0)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
    }
}
