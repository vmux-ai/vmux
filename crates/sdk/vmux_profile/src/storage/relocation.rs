use std::path::{Path, PathBuf};
use std::{fs, io};

use vmux_path::BoundedFile;

#[cfg(feature = "ecs")]
use crate::relocation::DirectoryChild;
use crate::relocation::EntryObservation;

const DISPLAY_NAME_MAX_BYTES: u64 = 4096;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeRelocation(pub PathBuf);

impl TryFrom<&Path> for EntryObservation {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        match fs::symlink_metadata(path) {
            Ok(metadata) => Ok(Self {
                exists: true,
                is_dir: metadata.file_type().is_dir(),
                is_symlink: metadata.file_type().is_symlink(),
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self {
                exists: false,
                is_dir: false,
                is_symlink: false,
            }),
            Err(error) => Err(error),
        }
    }
}

#[cfg(feature = "ecs")]
pub(crate) struct DirectoryChildren(pub(crate) Vec<DirectoryChild>);

#[cfg(feature = "ecs")]
impl TryFrom<&Path> for DirectoryChildren {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut children = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            children.push(DirectoryChild {
                name: entry.file_name(),
                is_dir: file_type.is_dir(),
                is_symlink: file_type.is_symlink(),
            });
        }
        children.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(Self(children))
    }
}

#[cfg(feature = "ecs")]
pub(crate) struct EnsuredParentDir(pub(crate) ());

#[cfg(feature = "ecs")]
impl TryFrom<&Path> for EnsuredParentDir {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let Some(parent) = path.parent() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation target has no parent directory",
            ));
        };
        fs::create_dir_all(parent)?;
        Ok(Self(()))
    }
}

#[cfg(feature = "ecs")]
pub(crate) struct PrunedEmptyDir(pub(crate) ());

#[cfg(feature = "ecs")]
impl TryFrom<&Path> for PrunedEmptyDir {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let observation = EntryObservation::try_from(path)?;
        if !observation.exists {
            return Ok(Self(()));
        }
        if observation.is_symlink {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to prune symlink",
            ));
        }
        if !observation.is_dir {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to prune non-directory",
            ));
        }
        fs::remove_dir(path)?;
        Ok(Self(()))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ObservedDisplayNameFile<'a>(pub(crate) &'a Path);

impl TryFrom<ObservedDisplayNameFile<'_>> for Option<String> {
    type Error = io::Error;

    fn try_from(file: ObservedDisplayNameFile<'_>) -> io::Result<Self> {
        BoundedFile::read_optional_regular_to_string(file.0, DISPLAY_NAME_MAX_BYTES)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn read_display_name_reads_regular_and_rejects_oversized_symlink_and_fifo() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        assert_eq!(
            Option::<String>::try_from(ObservedDisplayNameFile(missing.as_path())).unwrap(),
            None
        );

        let regular = dir.path().join("display_name");
        fs::write(&regular, "Work").unwrap();
        assert_eq!(
            Option::<String>::try_from(ObservedDisplayNameFile(regular.as_path()))
                .unwrap()
                .as_deref(),
            Some("Work")
        );

        let oversized = dir.path().join("oversized");
        fs::write(&oversized, vec![b'a'; 4097]).unwrap();
        assert_eq!(
            Option::<String>::try_from(ObservedDisplayNameFile(oversized.as_path()))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            symlink(&regular, &link).unwrap();
            assert!(Option::<String>::try_from(ObservedDisplayNameFile(link.as_path())).is_err());

            let fifo = dir.path().join("pipe");
            let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert!(Option::<String>::try_from(ObservedDisplayNameFile(fifo.as_path())).is_err());
        }
    }
}
