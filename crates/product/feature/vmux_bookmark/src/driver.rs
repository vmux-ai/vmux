use std::fs::OpenOptions;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(crate) struct StoreIo;

impl StoreIo {
    const MAX_BOOKMARK_STORE_BYTES: u64 = 16 * 1024 * 1024;

    pub(crate) fn read_to_string(path: &Path) -> std::io::Result<String> {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "bookmark store must be a regular file",
            ));
        }
        if meta.len() > Self::MAX_BOOKMARK_STORE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "bookmark store exceeds size limit",
            ));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        let file = options.open(path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() || opened.len() > Self::MAX_BOOKMARK_STORE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "bookmark store must be a regular file within size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(Self::MAX_BOOKMARK_STORE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_BOOKMARK_STORE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "bookmark store exceeds size limit",
            ));
        }
        String::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }

    pub(crate) fn stage_path(target: &Path) -> std::io::Result<PathBuf> {
        let parent = target.parent().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "bookmark store path requires a parent directory",
            )
        })?;
        std::fs::create_dir_all(parent)?;
        let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = target
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("bookmarks.ron");
        Ok(parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id())))
    }

    pub(crate) fn commit_temp(temp: &Path, target: &Path) -> std::io::Result<()> {
        let file = OpenOptions::new().read(true).open(temp)?;
        file.sync_all()?;
        drop(file);
        if let Err(error) = std::fs::rename(temp, target) {
            let _ = std::fs::remove_file(temp);
            return Err(error);
        }
        Ok(())
    }

    pub(crate) fn remove_temp(temp: &Path) {
        let _ = std::fs::remove_file(temp);
    }

    pub(crate) fn backup_failed(path: &Path) -> std::io::Result<PathBuf> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let backup = path.with_extension(format!("ron.restore-failed-{stamp}"));
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "bookmark store must be a regular file",
            ));
        }
        let raw = Self::read_to_string(path)?;
        vmux_path::AtomicFile::write(&backup, raw.as_bytes())?;
        Ok(backup)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn read_to_string_rejects_symlinks_and_fifos() {
        let temp = tempfile::tempdir().unwrap();
        let secret = temp.path().join("secret.ron");
        std::fs::write(&secret, "()").unwrap();
        let link = temp.path().join("bookmarks.ron");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        assert!(StoreIo::read_to_string(&link).is_err());

        std::fs::remove_file(&link).unwrap();
        let c_fifo = std::ffi::CString::new(link.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert!(StoreIo::read_to_string(&link).is_err());
    }
}
