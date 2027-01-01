use std::path::{Path, PathBuf};
use std::time::SystemTime;
use std::{fs, io};

use vmux_path::BoundedRegular;

use crate::ProjectsDirectoryError;
use crate::platform::BrowserProfileLinkCreated;

const MAX_PROTECTED_READ_BYTES: u64 = 1024 * 1024;

pub(crate) struct EnsuredProjectsDir(pub(crate) PathBuf);

impl TryFrom<PathBuf> for EnsuredProjectsDir {
    type Error = ProjectsDirectoryError;

    fn try_from(path: PathBuf) -> Result<Self, Self::Error> {
        fs::create_dir_all(&path).map_err(ProjectsDirectoryError::Create)?;
        path.canonicalize()
            .map(Self)
            .map_err(ProjectsDirectoryError::Resolve)
    }
}

pub(crate) struct EnsuredDir(pub(crate) ());

impl From<&Path> for EnsuredDir {
    fn from(path: &Path) -> Self {
        let _ = fs::create_dir_all(path);
        Self(())
    }
}

pub(crate) struct PreparedBrowserProfile(pub(crate) ());

impl TryFrom<&Path> for PreparedBrowserProfile {
    type Error = io::Error;

    fn try_from(destination: &Path) -> io::Result<Self> {
        if let Ok(metadata) = destination.symlink_metadata() {
            if metadata.file_type().is_symlink() && !destination.exists() {
                fs::remove_file(destination)?;
            } else {
                return Ok(Self(()));
            }
        }
        let Some(parent) = destination.parent() else {
            return Ok(Self(()));
        };
        if !parent.exists() {
            return Ok(Self(()));
        }
        let mut source = None;
        let mut newest = SystemTime::UNIX_EPOCH;
        for entry in fs::read_dir(parent)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir()
                || !entry.file_name().to_string_lossy().starts_with("local-")
            {
                continue;
            }
            let modified = entry.metadata()?.modified()?;
            if source.is_none() || modified > newest {
                newest = modified;
                source = Some(entry.path());
            }
        }
        if let Some(source) = source {
            let _ = BrowserProfileLinkCreated::try_from((source.as_path(), destination))?;
        }
        Ok(Self(()))
    }
}

pub(crate) struct OptionalProtectedBytes(pub(crate) Option<Vec<u8>>);

impl TryFrom<&Path> for OptionalProtectedBytes {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        Option::<Vec<u8>>::try_from(BoundedRegular(path, MAX_PROTECTED_READ_BYTES)).map(Self)
    }
}

pub(crate) struct RemovedOptionalFile(pub(crate) ());

impl TryFrom<&Path> for RemovedOptionalFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        match fs::remove_file(path) {
            Ok(()) => Ok(Self(())),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self(())),
            Err(error) => Err(error),
        }
    }
}
