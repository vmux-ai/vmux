#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::fs::File;
use std::fs::OpenOptions;
use std::io::{self, Read};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use crate::relocation::{DirectoryChild, EntryObservation};

pub(crate) struct RelocationFsDriver;

impl RelocationFsDriver {
    pub(crate) fn observe(path: &Path) -> io::Result<EntryObservation> {
        match std::fs::symlink_metadata(path) {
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

    pub(crate) fn read_directory_entries(path: &Path) -> io::Result<Vec<DirectoryChild>> {
        let mut children = Vec::new();
        for entry in std::fs::read_dir(path)? {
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

    pub(crate) fn create_dir_all(path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    pub(crate) fn remove_dir(path: &Path) -> io::Result<()> {
        std::fs::remove_dir(path)
    }

    const MAX_DISPLAY_NAME_BYTES: u64 = 4096;

    pub(crate) fn read_display_name(path: &Path) -> io::Result<Option<String>> {
        let pre_meta = match std::fs::symlink_metadata(path) {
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
        if pre_meta.len() > Self::MAX_DISPLAY_NAME_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "display_name exceeds size limit",
            ));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = match options.open(path) {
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
        if meta.len() > Self::MAX_DISPLAY_NAME_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "display_name exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(Self::MAX_DISPLAY_NAME_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_DISPLAY_NAME_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "display_name exceeds size limit",
            ));
        }
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(crate) fn open_directory(parent: &Path) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC)
            .open(parent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_display_name_reads_regular_and_rejects_oversized_symlink_and_fifo() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing");
        assert_eq!(
            RelocationFsDriver::read_display_name(&missing).unwrap(),
            None
        );

        let regular = dir.path().join("display_name");
        std::fs::write(&regular, "Work").unwrap();
        assert_eq!(
            RelocationFsDriver::read_display_name(&regular)
                .unwrap()
                .as_deref(),
            Some("Work")
        );

        let oversized = dir.path().join("oversized");
        std::fs::write(&oversized, vec![b'a'; 4097]).unwrap();
        assert_eq!(
            RelocationFsDriver::read_display_name(&oversized)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("link");
            std::os::unix::fs::symlink(&regular, &link).unwrap();
            assert!(RelocationFsDriver::read_display_name(&link).is_err());

            let fifo = dir.path().join("pipe");
            let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert!(RelocationFsDriver::read_display_name(&fifo).is_err());
        }
    }
}
