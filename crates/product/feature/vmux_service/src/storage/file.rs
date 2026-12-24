use vmux_path::{AtomicFile, BoundedFile};

pub(crate) struct PrivateFile(std::path::PathBuf);

impl PrivateFile {
    pub(crate) fn new(path: impl Into<std::path::PathBuf>) -> Self {
        Self(path.into())
    }

    pub(crate) fn write(&self, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        AtomicFile::write_private(&self.0, contents.as_ref())
    }
}

pub(crate) struct RemoteFs(std::path::PathBuf);

impl RemoteFs {
    pub(crate) const MAX_READ_BYTES: u64 = 1024 * 1024;

    pub(crate) fn read_bounded(
        path: &std::path::Path,
        max_bytes: u64,
        follow_symlinks: bool,
    ) -> std::io::Result<Vec<u8>> {
        let target = Self(path.to_path_buf());
        if follow_symlinks {
            BoundedFile::read_following_symlinks(&target.0, max_bytes)
        } else {
            BoundedFile::read_regular(&target.0, max_bytes)
        }
    }

    pub(crate) fn read_bounded_utf8(
        path: &std::path::Path,
        max_bytes: u64,
        follow_symlinks: bool,
    ) -> std::io::Result<String> {
        let target = Self(path.to_path_buf());
        if follow_symlinks {
            BoundedFile::read_following_symlinks_to_string(&target.0, max_bytes)
        } else {
            BoundedFile::read_regular_to_string(&target.0, max_bytes)
        }
    }

    pub(crate) fn read_to_string(path: &std::path::Path) -> std::io::Result<String> {
        Self::read_bounded_utf8(path, Self::MAX_READ_BYTES, false)
    }

    pub(crate) fn read_bundle_to_string(path: &std::path::Path) -> std::io::Result<String> {
        Self::read_bounded_utf8(path, Self::MAX_READ_BYTES, true)
    }

    pub(crate) fn write(path: &std::path::Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        let target = Self(path.to_path_buf());
        AtomicFile::write(&target.0, contents.as_ref())
    }

    pub(crate) fn remove_file(path: &std::path::Path) -> std::io::Result<()> {
        let target = Self(path.to_path_buf());
        std::fs::remove_file(&target.0)
    }
}

pub struct RemoteExposureIo(std::path::PathBuf);

impl RemoteExposureIo {
    pub fn persisted() -> Option<bool> {
        let state = Self(crate::RemotePaths::current().state());
        RemoteFs::read_to_string(&state.0)
            .ok()
            .map(|state| state.trim() == "enabled")
    }

    pub fn set_enabled(enabled: bool) -> std::io::Result<()> {
        let state = Self(crate::RemotePaths::current().state());
        RemoteFs::write(&state.0, if enabled { "enabled\n" } else { "disabled\n" })
    }

    pub fn clear() -> std::io::Result<()> {
        let state = Self(crate::RemotePaths::current().state());
        match RemoteFs::remove_file(&state.0) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::storage::authorization::AuthorizationFile;
    use crate::storage::service::ServiceFs;

    #[test]
    fn service_file_reads_and_auth_lock_reject_fifo_symlink_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("state.txt");
        std::fs::write(&regular, "enabled\n").unwrap();
        assert_eq!(RemoteFs::read_to_string(&regular).unwrap(), "enabled\n");
        assert_eq!(ServiceFs(&regular).read_to_string().unwrap(), "enabled\n");

        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert!(RemoteFs::read_to_string(&link).is_err());
        assert!(ServiceFs(&link).read_to_string().is_err());
        assert!(AuthorizationFile::read(&link).is_err());
        assert_eq!(RemoteFs::read_bundle_to_string(&link).unwrap(), "enabled\n");

        let fifo = dir.path().join("pipe.txt");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(RemoteFs::read_to_string(&fifo).is_err());
        assert!(ServiceFs(&fifo).read_to_string().is_err());
        assert!(AuthorizationFile::read(&fifo).is_err());

        let oversized = dir.path().join("huge.txt");
        std::fs::write(
            &oversized,
            vec![b'x'; RemoteFs::MAX_READ_BYTES as usize + 1],
        )
        .unwrap();
        assert!(RemoteFs::read_to_string(&oversized).is_err());
        assert!(AuthorizationFile::read(&oversized).is_err());

        let auth = dir.path().join("authorizations.ron");
        let lock = dir.path().join(".authorizations.ron.lock");
        std::os::unix::fs::symlink(&regular, &lock).unwrap();
        assert!(AuthorizationFile::with_lock(&auth, || Ok(())).is_err());
    }
}
