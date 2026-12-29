use std::path::{Path, PathBuf};
use std::{fs, io};

use vmux_path::BoundedFile;

use crate::platform::RelocatedNoReplace;
use crate::relocation::{DirectoryChild, EntryObservation};

struct DisplayNameFile(PathBuf);

impl DisplayNameFile {
    const MAX_BYTES: u64 = 4096;

    fn read(&self) -> io::Result<Option<String>> {
        BoundedFile::read_optional_regular_to_string(&self.0, Self::MAX_BYTES)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeRelocation(PathBuf);

impl NativeRelocation {
    pub fn observe(path: &Path) -> io::Result<EntryObservation> {
        let target = Self(path.to_path_buf());
        match fs::symlink_metadata(&target.0) {
            Ok(metadata) => Ok(EntryObservation {
                exists: true,
                is_dir: metadata.file_type().is_dir(),
                is_symlink: metadata.file_type().is_symlink(),
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(EntryObservation {
                exists: false,
                is_dir: false,
                is_symlink: false,
            }),
            Err(error) => Err(error),
        }
    }

    pub fn read_directory_entries(path: &Path) -> io::Result<Vec<DirectoryChild>> {
        let target = Self(path.to_path_buf());
        let mut children = Vec::new();
        for entry in fs::read_dir(&target.0)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            children.push(DirectoryChild {
                name: entry.file_name(),
                is_dir: file_type.is_dir(),
                is_symlink: file_type.is_symlink(),
            });
        }
        children.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(children)
    }

    pub fn ensure_parent(path: &Path) -> io::Result<()> {
        let target = Self(path.to_path_buf());
        let Some(parent) = target.0.parent() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation target has no parent directory",
            ));
        };
        fs::create_dir_all(parent)
    }

    pub fn remove_empty_directory(path: &Path) -> io::Result<()> {
        let target = Self(path.to_path_buf());
        let observation = Self::observe(&target.0)?;
        if observation.is_missing() {
            return Ok(());
        }
        if observation.is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to prune symlink",
            ));
        }
        if !observation.is_directory() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to prune non-directory",
            ));
        }
        fs::remove_dir(&target.0)
    }

    pub fn read_display_name(path: &Path) -> io::Result<Option<String>> {
        DisplayNameFile(path.to_path_buf()).read()
    }

    pub fn relocate_no_replace(source: &Path, target: &Path) -> io::Result<()> {
        RelocatedNoReplace::try_from((source, target)).map(|_| ())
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
        assert_eq!(NativeRelocation::read_display_name(&missing).unwrap(), None);

        let regular = dir.path().join("display_name");
        fs::write(&regular, "Work").unwrap();
        assert_eq!(
            NativeRelocation::read_display_name(&regular)
                .unwrap()
                .as_deref(),
            Some("Work")
        );

        let oversized = dir.path().join("oversized");
        fs::write(&oversized, vec![b'a'; 4097]).unwrap();
        assert_eq!(
            NativeRelocation::read_display_name(&oversized)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            symlink(&regular, &link).unwrap();
            assert!(NativeRelocation::read_display_name(&link).is_err());

            let fifo = dir.path().join("pipe");
            let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert!(NativeRelocation::read_display_name(&fifo).is_err());
        }
    }
}
