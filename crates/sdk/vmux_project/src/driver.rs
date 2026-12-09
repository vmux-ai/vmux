use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use crate::Error;

pub(crate) struct FilesystemIo;

impl FilesystemIo {
    const MAX_STORE_BYTES: u64 = 16 * 1024 * 1024;

    pub(crate) fn is_symlink(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink())
    }

    pub(crate) fn exists_symlink_metadata(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok()
    }

    pub(crate) fn create_dir_all(path: &Path) -> Result<(), Error> {
        std::fs::create_dir_all(path).map_err(|error| Error::Unavailable(error.to_string()))
    }

    pub(crate) fn read_to_string(path: &Path) -> std::io::Result<String> {
        let pre_meta = std::fs::symlink_metadata(path)?;
        if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "project store path must be a regular file",
            ));
        }
        if pre_meta.len() > Self::MAX_STORE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "project store file exceeds size limit",
            ));
        }
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path)?;
        let meta = file.metadata()?;
        if !meta.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "project store path must be a regular file",
            ));
        }
        if meta.len() > Self::MAX_STORE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "project store file exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(Self::MAX_STORE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_STORE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "project store file exceeds size limit",
            ));
        }
        String::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }

    #[cfg(unix)]
    pub(crate) fn symlink(original: &Path, link: &Path) -> Result<(), Error> {
        std::os::unix::fs::symlink(original, link)
            .map_err(|error| Error::Unavailable(error.to_string()))
    }

    pub(crate) fn imported_aliases(
        root: &Path,
        imports: &Path,
        directory: &vmux_path::PathIdentity,
    ) -> Result<Vec<PathBuf>, Error> {
        let entries = match std::fs::read_dir(imports) {
            Ok(entries) => entries,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(Vec::new());
            }
            Err(error) => return Err(Error::Unavailable(error.to_string())),
        };
        let mut paths = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| Error::Unavailable(error.to_string()))?;
            let path = entry.path();
            let Ok(target) = std::fs::read_link(&path) else {
                continue;
            };
            let target = if target.is_absolute() {
                target
            } else {
                imports.join(target)
            };
            if vmux_path::PathIdentity::resolve(&target) != *directory {
                continue;
            }
            if let Ok(relative) = path.strip_prefix(root) {
                paths.push(relative.to_path_buf());
            }
        }
        Ok(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_to_string_rejects_symlink_fifo_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join(".projects.ron");
        assert_eq!(
            FilesystemIo::read_to_string(&missing).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );

        let regular = dir.path().join("ok.ron");
        std::fs::write(&regular, "(version: 1)").unwrap();
        assert_eq!(
            FilesystemIo::read_to_string(&regular).unwrap(),
            "(version: 1)"
        );

        let oversized = dir.path().join("huge.ron");
        std::fs::write(
            &oversized,
            vec![b'a'; FilesystemIo::MAX_STORE_BYTES as usize + 1],
        )
        .unwrap();
        assert_eq!(
            FilesystemIo::read_to_string(&oversized).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("link.ron");
            std::os::unix::fs::symlink(&regular, &link).unwrap();
            assert!(FilesystemIo::read_to_string(&link).is_err());

            let fifo = dir.path().join("pipe.ron");
            let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert!(FilesystemIo::read_to_string(&fifo).is_err());
        }
    }
}
