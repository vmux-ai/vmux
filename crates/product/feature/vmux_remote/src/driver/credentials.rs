use std::fs::OpenOptions;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub(crate) struct CredentialsFile;

impl CredentialsFile {
    const MAX_CREDENTIALS_BYTES: u64 = 64 * 1024;

    pub(crate) fn read(path: &Path) -> Result<Option<String>, String> {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err("credentials path must be a regular file".to_string());
        }
        if meta.len() > Self::MAX_CREDENTIALS_BYTES {
            return Err("credentials file exceeds size limit".to_string());
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        let file = match options.open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let opened = file.metadata().map_err(|error| error.to_string())?;
        if !opened.file_type().is_file() || opened.len() > Self::MAX_CREDENTIALS_BYTES {
            return Err("credentials path must be a regular file within size limit".to_string());
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(Self::MAX_CREDENTIALS_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > Self::MAX_CREDENTIALS_BYTES {
            return Err("credentials file exceeds size limit".to_string());
        }
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn write(path: &Path, body: &[u8]) -> Result<(), String> {
        vmux_path::AtomicFile::write_private(path, body).map_err(|error| error.to_string())
    }

    pub(crate) fn remove(path: &Path) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn read_rejects_symlinks_fifos_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            CredentialsFile::read(&dir.path().join("missing")).unwrap(),
            None
        );

        let big = dir.path().join("big.json");
        std::fs::write(&big, "x".repeat(64 * 1024 + 16)).unwrap();
        assert!(CredentialsFile::read(&big).is_err());

        let secret = dir.path().join("secret.json");
        std::fs::write(&secret, "{}").unwrap();
        let link = dir.path().join("link.json");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        assert!(CredentialsFile::read(&link).is_err());

        let fifo = dir.path().join("pipe.json");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(CredentialsFile::read(&fifo).is_err());
    }
}
