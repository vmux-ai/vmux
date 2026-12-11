use std::fs::OpenOptions;
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static STAGE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub struct AtomicPublication {
    pub published: bool,
    pub result: io::Result<()>,
}

pub struct AtomicFile;

impl AtomicFile {
    pub fn write(path: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
        Self::write_observed(path, bytes).result
    }

    pub fn write_observed(path: impl AsRef<Path>, bytes: &[u8]) -> AtomicPublication {
        let path = path.as_ref();
        let mut publication = AtomicPublication {
            published: false,
            result: Ok(()),
        };
        publication.result = Self::publish(path, bytes, None, &mut publication.published);
        publication
    }

    pub fn write_with_mode(path: impl AsRef<Path>, bytes: &[u8], mode: u32) -> io::Result<()> {
        let mut published = false;
        Self::publish(path.as_ref(), bytes, Some(mode), &mut published)
    }

    pub fn write_private(path: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
        Self::write_with_mode(path, bytes, 0o600)
    }

    pub fn ensure_parent(path: impl AsRef<Path>) -> io::Result<()> {
        let Some(parent) = path
            .as_ref()
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        else {
            return Ok(());
        };
        std::fs::create_dir_all(parent)
    }

    pub fn stage_path(target: impl AsRef<Path>, fallback_name: &str) -> io::Result<PathBuf> {
        let target = target.as_ref();
        let parent = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let seq = STAGE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = target
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(fallback_name);
        Ok(parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id())))
    }

    pub fn commit_temp(temp: impl AsRef<Path>, target: impl AsRef<Path>) -> io::Result<()> {
        let temp = temp.as_ref();
        let target = target.as_ref();
        let parent = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let file = OpenOptions::new().read(true).open(temp)?;
        file.sync_all()?;
        drop(file);
        if let Err(error) = std::fs::rename(temp, target) {
            let _ = std::fs::remove_file(temp);
            return Err(error);
        }
        Self::sync_parent(parent)
    }

    pub fn remove_temp(temp: impl AsRef<Path>) {
        let _ = std::fs::remove_file(temp);
    }

    pub fn backup_regular(
        path: impl AsRef<Path>,
        max_bytes: u64,
        extension_prefix: &str,
    ) -> io::Result<PathBuf> {
        let path = path.as_ref();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let backup = path.with_extension(format!("{extension_prefix}-{stamp}"));
        let raw = crate::BoundedFile::read_regular(path, max_bytes)?;
        Self::write(&backup, &raw)?;
        Ok(backup)
    }

    fn publish(
        path: &Path,
        bytes: &[u8],
        mode: Option<u32>,
        published: &mut bool,
    ) -> io::Result<()> {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let permissions = match mode {
            Some(mode) => Self::mode_permissions(mode),
            None => std::fs::metadata(path)
                .ok()
                .map(|metadata| metadata.permissions()),
        };
        std::fs::create_dir_all(parent)?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        if let Some(permissions) = permissions {
            temporary.as_file().set_permissions(permissions)?;
        }
        temporary.write_all(bytes)?;
        temporary.flush()?;
        temporary.as_file().sync_all()?;
        temporary.persist(path).map_err(|error| error.error)?;
        *published = true;
        Self::sync_parent(parent)
    }

    #[cfg(unix)]
    fn mode_permissions(mode: u32) -> Option<std::fs::Permissions> {
        Some(std::fs::Permissions::from_mode(mode))
    }

    #[cfg(not(unix))]
    fn mode_permissions(_mode: u32) -> Option<std::fs::Permissions> {
        None
    }

    #[cfg(unix)]
    fn sync_parent(parent: &Path) -> io::Result<()> {
        std::fs::File::open(parent)?.sync_all()
    }

    #[cfg(not(unix))]
    fn sync_parent(_parent: &Path) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_file_creates_parent_and_replaces_existing_contents() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested/state.ron");

        AtomicFile::write(&path, b"first").unwrap();
        AtomicFile::write(&path, b"second").unwrap();

        assert_eq!(std::fs::read(path).unwrap(), b"second");
    }

    #[cfg(unix)]
    #[test]
    fn atomic_file_preserves_existing_permissions() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("executable");
        std::fs::write(&path, b"first").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();

        AtomicFile::write(&path, b"second").unwrap();

        let mode = std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_file_write_with_mode_and_private_set_permissions_before_persist() {
        let directory = tempfile::tempdir().unwrap();
        let secret = directory.path().join("nested/secret.pem");
        let tool = directory.path().join("nested/tool");

        AtomicFile::write_private(&secret, b"top-secret").unwrap();
        AtomicFile::write_with_mode(&tool, b"#!/bin/sh\n", 0o755).unwrap();

        assert_eq!(std::fs::read(&secret).unwrap(), b"top-secret");
        assert_eq!(
            std::fs::metadata(&secret).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(&tool).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }
}
