use std::fs::OpenOptions;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::platform::{Platform, ProfilePlatform};
use crate::relocation::{DirectoryChild, EntryObservation};

struct DisplayNameFile(PathBuf);

impl DisplayNameFile {
    const MAX_BYTES: u64 = 4096;

    fn read(&self) -> io::Result<Option<String>> {
        let pre_meta = match std::fs::symlink_metadata(&self.0) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "display_name must be a regular file",
            ));
        }
        if pre_meta.len() > Self::MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "display_name exceeds size limit",
            ));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        Platform::apply_nofollow_nonblock(&mut options);
        let file = match options.open(&self.0) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let meta = file.metadata()?;
        if !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "display_name must be a regular file",
            ));
        }
        if meta.len() > Self::MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "display_name exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(Self::MAX_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "display_name exceeds size limit",
            ));
        }
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeRelocation(PathBuf);

impl NativeRelocation {
    pub fn observe(path: &Path) -> io::Result<EntryObservation> {
        let target = Self(path.to_path_buf());
        match std::fs::symlink_metadata(&target.0) {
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
        for entry in std::fs::read_dir(&target.0)? {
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
        std::fs::create_dir_all(parent)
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
        std::fs::remove_dir(&target.0)
    }

    pub fn read_display_name(path: &Path) -> io::Result<Option<String>> {
        DisplayNameFile(path.to_path_buf()).read()
    }

    pub fn relocate_no_replace(source: &Path, target: &Path) -> io::Result<()> {
        Platform::relocate_no_replace(source, target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_display_name_reads_regular_and_rejects_oversized_symlink_and_fifo() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        assert_eq!(NativeRelocation::read_display_name(&missing).unwrap(), None);

        let regular = dir.path().join("display_name");
        std::fs::write(&regular, "Work").unwrap();
        assert_eq!(
            NativeRelocation::read_display_name(&regular)
                .unwrap()
                .as_deref(),
            Some("Work")
        );

        let oversized = dir.path().join("oversized");
        std::fs::write(&oversized, vec![b'a'; 4097]).unwrap();
        assert_eq!(
            NativeRelocation::read_display_name(&oversized)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&regular, &link).unwrap();
            assert!(NativeRelocation::read_display_name(&link).is_err());

            let fifo = dir.path().join("pipe");
            let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert!(NativeRelocation::read_display_name(&fifo).is_err());
        }
    }
}
