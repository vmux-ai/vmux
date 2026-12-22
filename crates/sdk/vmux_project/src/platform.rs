use std::path::{Path, PathBuf};

#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

use crate::Error;

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) trait ProjectPlatform {
    const MAX_STORE_BYTES: u64 = 16 * 1024 * 1024;

    fn is_symlink(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink())
    }

    fn exists_symlink_metadata(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok()
    }

    fn create_dir_all(path: &Path) -> Result<(), Error> {
        std::fs::create_dir_all(path).map_err(|error| Error::Unavailable(error.to_string()))
    }

    fn read_to_string(path: &Path) -> std::io::Result<String> {
        vmux_path::BoundedFile::read_regular_to_string(path, Self::MAX_STORE_BYTES)
    }

    fn symlink_dir(original: &Path, link: &Path) -> Result<(), Error>;

    fn canonicalize_root(path: &Path) -> PathBuf {
        PathBuf::from(vmux_path::PathIdentity::resolve(path))
    }

    fn roots_match(left: &Path, right: &Path) -> bool {
        left == right
    }

    fn strip_root_prefix(root: &Path, path: &Path) -> Option<PathBuf> {
        path.strip_prefix(root).ok().map(Path::to_path_buf)
    }

    fn imported_aliases(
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
            let resolved_target = Self::canonicalize_root(&target);
            let resolved_dir = Self::canonicalize_root(directory.as_path());
            if !Self::roots_match(&resolved_target, &resolved_dir) {
                continue;
            }
            if let Some(relative) = Self::strip_root_prefix(root, &path) {
                paths.push(relative);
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
            Host::read_to_string(&missing).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );

        let regular = dir.path().join("ok.ron");
        std::fs::write(&regular, "(version: 1)").unwrap();
        assert_eq!(Host::read_to_string(&regular).unwrap(), "(version: 1)");

        let oversized = dir.path().join("huge.ron");
        std::fs::write(&oversized, vec![b'a'; Host::MAX_STORE_BYTES as usize + 1]).unwrap();
        assert_eq!(
            Host::read_to_string(&oversized).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("link.ron");
            std::os::unix::fs::symlink(&regular, &link).unwrap();
            assert!(Host::read_to_string(&link).is_err());

            let fifo = dir.path().join("pipe.ron");
            let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert!(Host::read_to_string(&fifo).is_err());
        }
    }
}
