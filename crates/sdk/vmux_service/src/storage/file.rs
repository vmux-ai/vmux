use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};

use vmux_path::{AtomicPublication, BoundedRegular, BoundedSymlink, SecurePath};

pub(crate) const MAX_REMOTE_READ_BYTES: u64 = 1024 * 1024;

pub(crate) struct PrivateFileWritten;

impl TryFrom<(&Path, &[u8])> for PrivateFileWritten {
    type Error = io::Error;

    fn try_from((path, contents): (&Path, &[u8])) -> io::Result<Self> {
        AtomicPublication::from((path, contents, SecurePath::PRIVATE_FILE_MODE)).result?;
        Ok(Self)
    }
}

pub(crate) struct RemoteFileText(pub(crate) String);

impl TryFrom<&Path> for RemoteFileText {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        String::try_from(BoundedRegular(path, MAX_REMOTE_READ_BYTES)).map(Self)
    }
}

pub(crate) struct BundleFileText(pub(crate) String);

impl TryFrom<&Path> for BundleFileText {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        String::try_from(BoundedSymlink(path, MAX_REMOTE_READ_BYTES)).map(Self)
    }
}

pub(crate) struct RemoteFileWritten;

impl TryFrom<(&Path, &[u8])> for RemoteFileWritten {
    type Error = io::Error;

    fn try_from((path, contents): (&Path, &[u8])) -> io::Result<Self> {
        AtomicPublication::from((path, contents)).result?;
        Ok(Self)
    }
}

pub(crate) struct RemoteFileRemoved;

impl TryFrom<&Path> for RemoteFileRemoved {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::remove_file(path)?;
        Ok(Self)
    }
}

pub(crate) struct CanonicalRemotePath(pub(crate) PathBuf);

impl TryFrom<&Path> for CanonicalRemotePath {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::canonicalize(path).map(Self)
    }
}

pub(crate) struct RemoteFileMetadata(pub(crate) Metadata);

impl TryFrom<&Path> for RemoteFileMetadata {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        fs::metadata(path).map(Self)
    }
}

pub struct RemoteExposureIo(pub PathBuf);

#[derive(Clone, Copy)]
pub(crate) struct PersistedRemoteExposure(pub(crate) Option<bool>);

impl From<()> for PersistedRemoteExposure {
    fn from((): ()) -> Self {
        let path = crate::RemotePaths::default().state;
        Self(
            RemoteFileText::try_from(path.as_path())
                .ok()
                .map(|state| state.0.trim() == "enabled"),
        )
    }
}

pub(crate) struct RemoteExposureUpdated;

impl TryFrom<Option<bool>> for RemoteExposureUpdated {
    type Error = io::Error;

    fn try_from(enabled: Option<bool>) -> io::Result<Self> {
        let path = crate::RemotePaths::default().state;
        match enabled {
            Some(enabled) => {
                let bytes = if enabled {
                    b"enabled\n".as_slice()
                } else {
                    b"disabled\n".as_slice()
                };
                let _ = RemoteFileWritten::try_from((path.as_path(), bytes))?;
                Ok(Self)
            }
            None => match RemoteFileRemoved::try_from(path.as_path()) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(Self),
            },
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::ffi::CString;
    use std::os::unix::fs::symlink;

    use vmux_test::TempDir;

    use super::*;
    use crate::platform::LockedAuthorizationFile;
    use crate::storage::authorization::{AuthorizationFile, StoredAuthorizations};
    use crate::storage::service::ServiceFs;

    #[test]
    fn service_file_reads_and_auth_lock_reject_fifo_symlink_and_oversized_files() {
        let dir = TempDir::new("vmux-svc-file").unwrap();
        let regular = dir.write_file("state.txt", "enabled\n").unwrap();
        assert_eq!(
            RemoteFileText::try_from(regular.as_path()).unwrap().0,
            "enabled\n"
        );
        assert_eq!(String::try_from(ServiceFs(&regular)).unwrap(), "enabled\n");

        let link = dir.path().join("link.txt");
        symlink(&regular, &link).unwrap();
        assert!(RemoteFileText::try_from(link.as_path()).is_err());
        assert!(String::try_from(ServiceFs(&link)).is_err());
        assert!(
            Option::<(u64, StoredAuthorizations)>::try_from(&AuthorizationFile(link.clone()))
                .is_err()
        );
        assert_eq!(
            BundleFileText::try_from(link.as_path()).unwrap().0,
            "enabled\n"
        );

        let fifo = dir.path().join("pipe.txt");
        let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        assert!(RemoteFileText::try_from(fifo.as_path()).is_err());
        assert!(String::try_from(ServiceFs(&fifo)).is_err());
        assert!(
            Option::<(u64, StoredAuthorizations)>::try_from(&AuthorizationFile(fifo.clone()))
                .is_err()
        );

        let oversized = dir.path().join("huge.txt");
        fs::write(&oversized, vec![b'x'; MAX_REMOTE_READ_BYTES as usize + 1]).unwrap();
        assert!(RemoteFileText::try_from(oversized.as_path()).is_err());
        assert!(
            Option::<(u64, StoredAuthorizations)>::try_from(&AuthorizationFile(oversized.clone()))
                .is_err()
        );

        let auth = dir.path().join("authorizations.ron");
        let lock = dir.path().join(".authorizations.ron.lock");
        symlink(&regular, &lock).unwrap();
        assert!(LockedAuthorizationFile::try_from(auth.as_path()).is_err());
    }
}
