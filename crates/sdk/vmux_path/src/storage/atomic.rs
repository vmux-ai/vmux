use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::platform::ParentDirSynced;
use crate::storage::codec::FileCodecError;
use crate::storage::secure::SecurePath;

static STAGE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub struct AtomicPublication {
    pub published: bool,
    pub result: io::Result<()>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtomicFile(PathBuf);

impl AtomicFile {
    pub fn write(path: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
        Self::write_observed(path, bytes).result
    }

    pub fn write_observed(path: impl AsRef<Path>, bytes: &[u8]) -> AtomicPublication {
        let mut publication = AtomicPublication {
            published: false,
            result: Ok(()),
        };
        publication.result =
            AtomicWriter(path.as_ref()).publish(bytes, None, &mut publication.published);
        publication
    }

    pub fn write_with_mode(path: impl AsRef<Path>, bytes: &[u8], mode: u32) -> io::Result<()> {
        let mut published = false;
        AtomicWriter(path.as_ref()).publish(bytes, Some(mode), &mut published)
    }

    pub fn write_private(path: impl AsRef<Path>, bytes: &[u8]) -> io::Result<()> {
        Self::write_with_mode(path, bytes, SecurePath::PRIVATE_FILE_MODE)
    }

    pub fn write_encoded<T, B, E>(
        path: impl AsRef<Path>,
        value: &T,
        encode: impl FnOnce(&T) -> Result<B, E>,
    ) -> Result<(), FileCodecError<E>>
    where
        B: AsRef<[u8]>,
    {
        let encoded = encode(value).map_err(FileCodecError::Encode)?;
        Self::write(path, encoded.as_ref())?;
        Ok(())
    }

    pub fn write_encoded_private<T, B, E>(
        path: impl AsRef<Path>,
        value: &T,
        encode: impl FnOnce(&T) -> Result<B, E>,
    ) -> Result<(), FileCodecError<E>>
    where
        B: AsRef<[u8]>,
    {
        let encoded = encode(value).map_err(FileCodecError::Encode)?;
        Self::write_private(path, encoded.as_ref())?;
        Ok(())
    }

    pub fn write_encoded_with_mode<T, B, E>(
        path: impl AsRef<Path>,
        value: &T,
        mode: u32,
        encode: impl FnOnce(&T) -> Result<B, E>,
    ) -> Result<(), FileCodecError<E>>
    where
        B: AsRef<[u8]>,
    {
        let encoded = encode(value).map_err(FileCodecError::Encode)?;
        Self::write_with_mode(path, encoded.as_ref(), mode)?;
        Ok(())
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

    pub fn next_temp_sequence() -> u64 {
        STAGE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    }

    pub fn stage_path(target: impl AsRef<Path>, fallback_name: &str) -> io::Result<PathBuf> {
        AtomicWriter(target.as_ref()).stage_path(fallback_name)
    }

    pub fn commit_temp(temp: impl AsRef<Path>, target: impl AsRef<Path>) -> io::Result<()> {
        AtomicWriter(target.as_ref()).commit_temp(temp.as_ref())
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

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

struct AtomicWriter<'a>(&'a Path);

impl AtomicWriter<'_> {
    fn stage_path(&self, fallback_name: &str) -> io::Result<PathBuf> {
        let parent = self
            .0
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let seq = AtomicFile::next_temp_sequence();
        let name = self
            .0
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(fallback_name);
        Ok(parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id())))
    }

    fn commit_temp(&self, temp: &Path) -> io::Result<()> {
        let parent = self
            .0
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let file = OpenOptions::new().read(true).open(temp)?;
        file.sync_all()?;
        drop(file);
        if let Err(error) = std::fs::rename(temp, self.0) {
            let _ = std::fs::remove_file(temp);
            return Err(error);
        }
        ParentDirSynced::try_from(parent).map(|_| ())
    }

    fn publish(&self, bytes: &[u8], mode: Option<u32>, published: &mut bool) -> io::Result<()> {
        let parent = self
            .0
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let existing_permissions = match mode {
            Some(_) => None,
            None => std::fs::metadata(self.0)
                .ok()
                .map(|metadata| metadata.permissions()),
        };
        std::fs::create_dir_all(parent)?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
        if let Some(mode) = mode {
            SecurePath::set_file_mode(temporary.as_file(), mode)?;
        } else if let Some(permissions) = existing_permissions {
            temporary.as_file().set_permissions(permissions)?;
        }
        temporary.write_all(bytes)?;
        temporary.flush()?;
        temporary.as_file().sync_all()?;
        temporary.persist(self.0).map_err(|error| error.error)?;
        *published = true;
        ParentDirSynced::try_from(parent).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[derive(Debug, PartialEq, Eq, thiserror::Error)]
    #[error("encode failed: {0}")]
    struct FakeEncodeError(&'static str);

    #[test]
    fn next_temp_sequence_is_strictly_monotonic_and_unique_across_threads() {
        let first = AtomicFile::next_temp_sequence();
        let second = AtomicFile::next_temp_sequence();
        let third = AtomicFile::next_temp_sequence();
        assert!(second > first);
        assert!(third > second);

        let per_thread = 64usize;
        let thread_count = 4usize;
        let collected: Vec<u64> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..thread_count)
                .map(|_| {
                    scope.spawn(|| {
                        let mut values = Vec::with_capacity(per_thread);
                        for _ in 0..per_thread {
                            values.push(AtomicFile::next_temp_sequence());
                        }
                        values
                    })
                })
                .collect();
            let mut all = Vec::with_capacity(per_thread * thread_count);
            for handle in handles {
                all.extend(handle.join().unwrap());
            }
            all
        });
        let unique: std::collections::BTreeSet<u64> = collected.iter().copied().collect();
        assert_eq!(unique.len(), per_thread * thread_count);
        assert!(unique.iter().all(|&value| value > third));
    }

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

    #[test]
    fn atomic_file_write_encoded_supports_bytes_strings_private_mode_and_preserves_existing_on_error()
     {
        let directory = tempfile::tempdir().unwrap();
        let json_path = directory.path().join("state.json");
        let ron_path = directory.path().join("secret.ron");

        AtomicFile::write_encoded(&json_path, &("ok", 7u32), |(label, count)| {
            Ok::<Vec<u8>, FakeEncodeError>(
                format!("{{\"label\":\"{label}\",\"count\":{count}}}").into_bytes(),
            )
        })
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&json_path).unwrap(),
            "{\"label\":\"ok\",\"count\":7}"
        );

        AtomicFile::write_encoded_private(&ron_path, &"token-123", |value| {
            Ok::<String, FakeEncodeError>(format!("(token: \"{value}\")"))
        })
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&ron_path).unwrap(),
            "(token: \"token-123\")"
        );
        #[cfg(unix)]
        assert_eq!(
            std::fs::metadata(&ron_path).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let error = AtomicFile::write_encoded(&json_path, &"bad", |_| {
            Err::<Vec<u8>, FakeEncodeError>(FakeEncodeError("invalid payload"))
        })
        .unwrap_err();
        assert!(matches!(
            error,
            FileCodecError::Encode(FakeEncodeError("invalid payload"))
        ));
        assert_eq!(
            std::fs::read_to_string(&json_path).unwrap(),
            "{\"label\":\"ok\",\"count\":7}"
        );
    }
}
