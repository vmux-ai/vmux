use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

pub(crate) struct PrivateFile(std::path::PathBuf);

impl PrivateFile {
    pub(crate) fn new(path: impl Into<std::path::PathBuf>) -> Self {
        Self(path.into())
    }

    pub(crate) fn write(&self, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        vmux_path::AtomicFile::write_private(&self.0, contents.as_ref())
    }
}

pub(crate) struct RemoteFs;

impl RemoteFs {
    pub(crate) const MAX_READ_BYTES: u64 = 1024 * 1024;

    pub(crate) fn read_bounded(
        path: &std::path::Path,
        max_bytes: u64,
        follow_symlinks: bool,
    ) -> std::io::Result<Vec<u8>> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            let flags = if follow_symlinks {
                libc::O_NONBLOCK
            } else {
                libc::O_NOFOLLOW | libc::O_NONBLOCK
            };
            options.custom_flags(flags);
        }
        #[cfg(not(unix))]
        if !follow_symlinks && std::fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path must be a regular file",
            ));
        }
        let file = options.open(path)?;
        let metadata = file.metadata()?;
        if !metadata.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path must be a regular file",
            ));
        }
        if metadata.len() > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        Ok(bytes)
    }

    pub(crate) fn read_bounded_utf8(
        path: &std::path::Path,
        max_bytes: u64,
        follow_symlinks: bool,
    ) -> std::io::Result<String> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            let flags = if follow_symlinks {
                libc::O_NONBLOCK
            } else {
                libc::O_NOFOLLOW | libc::O_NONBLOCK
            };
            options.custom_flags(flags);
        }
        #[cfg(not(unix))]
        if !follow_symlinks && std::fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path must be a regular file",
            ));
        }
        let file = options.open(path)?;
        let metadata = file.metadata()?;
        if !metadata.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "path must be a regular file",
            ));
        }
        if metadata.len() > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "file exceeds size limit",
            ));
        }
        String::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }

    pub(crate) fn read_to_string(path: &std::path::Path) -> std::io::Result<String> {
        Self::read_bounded_utf8(path, Self::MAX_READ_BYTES, false)
    }

    pub(crate) fn read_bundle_to_string(path: &std::path::Path) -> std::io::Result<String> {
        Self::read_bounded_utf8(path, Self::MAX_READ_BYTES, true)
    }

    pub(crate) fn write(path: &std::path::Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        vmux_path::AtomicFile::write(path, contents.as_ref())
    }

    pub(crate) fn remove_file(path: &std::path::Path) -> std::io::Result<()> {
        std::fs::remove_file(path)
    }
}

pub struct RemoteExposureIo;

impl RemoteExposureIo {
    pub fn persisted() -> Option<bool> {
        RemoteFs::read_to_string(&crate::RemotePaths::current().state())
            .ok()
            .map(|state| state.trim() == "enabled")
    }

    pub fn set_enabled(enabled: bool) -> std::io::Result<()> {
        RemoteFs::write(
            &crate::RemotePaths::current().state(),
            if enabled { "enabled\n" } else { "disabled\n" },
        )
    }

    pub fn clear() -> std::io::Result<()> {
        match RemoteFs::remove_file(&crate::RemotePaths::current().state()) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::driver::authorization::AuthorizationFile;
    use crate::driver::service::ServiceFsIo;

    #[test]
    fn service_file_reads_and_auth_lock_reject_fifo_symlink_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let regular = dir.path().join("state.txt");
        std::fs::write(&regular, "enabled\n").unwrap();
        assert_eq!(RemoteFs::read_to_string(&regular).unwrap(), "enabled\n");
        assert_eq!(ServiceFsIo::read_to_string(&regular).unwrap(), "enabled\n");

        let link = dir.path().join("link.txt");
        std::os::unix::fs::symlink(&regular, &link).unwrap();
        assert!(RemoteFs::read_to_string(&link).is_err());
        assert!(ServiceFsIo::read_to_string(&link).is_err());
        assert!(AuthorizationFile::read(&link).is_err());
        assert_eq!(RemoteFs::read_bundle_to_string(&link).unwrap(), "enabled\n");

        let fifo = dir.path().join("pipe.txt");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(RemoteFs::read_to_string(&fifo).is_err());
        assert!(ServiceFsIo::read_to_string(&fifo).is_err());
        assert!(AuthorizationFile::read(&fifo).is_err());

        let oversized = dir.path().join("huge.txt");
        std::fs::write(
            &oversized,
            vec![b'x'; RemoteFs::MAX_READ_BYTES as usize + 1],
        )
        .unwrap();
        assert!(RemoteFs::read_to_string(&oversized).is_err());
        assert!(AuthorizationFile::read(&oversized).is_err());

        let auth = dir.path().join("authorizations.json");
        let lock = auth.with_extension("json.lock");
        std::os::unix::fs::symlink(&regular, &lock).unwrap();
        assert!(AuthorizationFile::with_lock(&auth, || Ok(())).is_err());
    }
}
