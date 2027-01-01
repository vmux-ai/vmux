use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::platform::ParentDirSynced;
use crate::storage::bounded::BoundedRegular;
use crate::storage::codec::FileCodecError;
use crate::storage::secure::FileModeSet;

static STAGE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub struct AtomicPublication {
    pub published: bool,
    pub result: io::Result<()>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AtomicFile(pub PathBuf);

#[derive(Clone, Copy, Debug)]
pub struct AtomicEncoded;

impl<T, B, E, F> TryFrom<(&Path, &T, F)> for AtomicEncoded
where
    B: AsRef<[u8]>,
    F: FnOnce(&T) -> Result<B, E>,
{
    type Error = FileCodecError<E>;

    fn try_from((path, value, encode): (&Path, &T, F)) -> Result<Self, Self::Error> {
        let encoded = encode(value).map_err(FileCodecError::Encode)?;
        AtomicPublication::from((path, encoded.as_ref())).result?;
        Ok(Self)
    }
}

impl<T, B, E, F> TryFrom<(&Path, &T, u32, F)> for AtomicEncoded
where
    B: AsRef<[u8]>,
    F: FnOnce(&T) -> Result<B, E>,
{
    type Error = FileCodecError<E>;

    fn try_from((path, value, mode, encode): (&Path, &T, u32, F)) -> Result<Self, Self::Error> {
        let encoded = encode(value).map_err(FileCodecError::Encode)?;
        AtomicPublication::from((path, encoded.as_ref(), mode)).result?;
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ParentDirEnsured;

impl TryFrom<&Path> for ParentDirEnsured {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        else {
            return Ok(Self);
        };
        fs::create_dir_all(parent)?;
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TempSequence(pub u64);

impl From<()> for TempSequence {
    fn from((): ()) -> Self {
        Self(STAGE_SEQUENCE.fetch_add(1, Ordering::Relaxed))
    }
}

impl TryFrom<(&Path, u64, &str)> for AtomicFile {
    type Error = io::Error;

    fn try_from((path, max_bytes, extension_prefix): (&Path, u64, &str)) -> io::Result<Self> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let backup = path.with_extension(format!("{extension_prefix}-{stamp}"));
        let raw = Vec::<u8>::try_from(BoundedRegular(path, max_bytes))?;
        AtomicPublication::from((backup.as_path(), raw.as_slice())).result?;
        Ok(Self(backup))
    }
}

impl AsRef<Path> for AtomicFile {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl From<(&Path, &[u8])> for AtomicPublication {
    fn from((target, bytes): (&Path, &[u8])) -> Self {
        Self::from((target, bytes, None))
    }
}

impl From<(&Path, &[u8], u32)> for AtomicPublication {
    fn from((target, bytes, mode): (&Path, &[u8], u32)) -> Self {
        Self::from((target, bytes, Some(mode)))
    }
}

impl From<(&Path, &[u8], Option<u32>)> for AtomicPublication {
    fn from((target, bytes, mode): (&Path, &[u8], Option<u32>)) -> Self {
        let mut publication = Self {
            published: false,
            result: Ok(()),
        };
        let parent = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let existing_permissions = match mode {
            Some(_) => None,
            None => fs::metadata(target)
                .ok()
                .map(|metadata| metadata.permissions()),
        };
        if let Err(error) = fs::create_dir_all(parent) {
            publication.result = Err(error);
            return publication;
        }
        let mut temporary = match tempfile::NamedTempFile::new_in(parent) {
            Ok(temporary) => temporary,
            Err(error) => {
                publication.result = Err(error);
                return publication;
            }
        };
        let mode_result = if let Some(mode) = mode {
            FileModeSet::try_from((temporary.as_file(), mode)).map(|_| ())
        } else if let Some(permissions) = existing_permissions {
            temporary.as_file().set_permissions(permissions)
        } else {
            Ok(())
        };
        if let Err(error) = mode_result
            .and_then(|()| temporary.write_all(bytes))
            .and_then(|()| temporary.flush())
            .and_then(|()| temporary.as_file().sync_all())
        {
            publication.result = Err(error);
            return publication;
        }
        if let Err(error) = temporary.persist(target) {
            publication.result = Err(error.error);
            return publication;
        }
        publication.published = true;
        publication.result = ParentDirSynced::try_from(parent).map(|_| ());
        publication
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    use std::thread;

    use crate::storage::secure::SecurePath;

    use super::*;

    #[derive(Debug, PartialEq, Eq, thiserror::Error)]
    #[error("encode failed: {0}")]
    struct FakeEncodeError(&'static str);

    #[test]
    fn next_temp_sequence_is_strictly_monotonic_and_unique_across_threads() {
        let first = TempSequence::from(()).0;
        let second = TempSequence::from(()).0;
        let third = TempSequence::from(()).0;
        assert!(second > first);
        assert!(third > second);

        let per_thread = 64usize;
        let thread_count = 4usize;
        let collected: Vec<u64> = thread::scope(|scope| {
            let handles: Vec<_> = (0..thread_count)
                .map(|_| {
                    scope.spawn(|| {
                        let mut values = Vec::with_capacity(per_thread);
                        for _ in 0..per_thread {
                            values.push(TempSequence::from(()).0);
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
        let unique: BTreeSet<u64> = collected.iter().copied().collect();
        assert_eq!(unique.len(), per_thread * thread_count);
        assert!(unique.iter().all(|&value| value > third));
    }

    #[test]
    fn atomic_file_creates_parent_and_replaces_existing_contents() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested/state.ron");

        AtomicPublication::from((path.as_path(), b"first".as_slice()))
            .result
            .unwrap();
        AtomicPublication::from((path.as_path(), b"second".as_slice()))
            .result
            .unwrap();

        assert_eq!(fs::read(path).unwrap(), b"second");
    }

    #[cfg(unix)]
    #[test]
    fn atomic_file_preserves_existing_permissions() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("executable");
        fs::write(&path, b"first").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();

        AtomicPublication::from((path.as_path(), b"second".as_slice()))
            .result
            .unwrap();

        let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }

    #[cfg(unix)]
    #[test]
    fn atomic_file_write_with_mode_and_private_set_permissions_before_persist() {
        let directory = tempfile::tempdir().unwrap();
        let secret = directory.path().join("nested/secret.pem");
        let tool = directory.path().join("nested/tool");

        AtomicPublication::from((
            secret.as_path(),
            b"top-secret".as_slice(),
            SecurePath::PRIVATE_FILE_MODE,
        ))
        .result
        .unwrap();
        AtomicPublication::from((tool.as_path(), b"#!/bin/sh\n".as_slice(), 0o755))
            .result
            .unwrap();

        assert_eq!(fs::read(&secret).unwrap(), b"top-secret");
        assert_eq!(
            fs::metadata(&secret).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&tool).unwrap().permissions().mode() & 0o777,
            0o755
        );
    }

    #[test]
    fn atomic_file_write_encoded_supports_bytes_strings_private_mode_and_preserves_existing_on_error()
     {
        let directory = tempfile::tempdir().unwrap();
        let json_path = directory.path().join("state.json");
        let ron_path = directory.path().join("secret.ron");

        AtomicEncoded::try_from((
            json_path.as_path(),
            &("ok", 7u32),
            |(label, count): &(&str, u32)| {
                Ok::<Vec<u8>, FakeEncodeError>(
                    format!("{{\"label\":\"{label}\",\"count\":{count}}}").into_bytes(),
                )
            },
        ))
        .unwrap();
        assert_eq!(
            fs::read_to_string(&json_path).unwrap(),
            "{\"label\":\"ok\",\"count\":7}"
        );

        AtomicEncoded::try_from((
            ron_path.as_path(),
            &"token-123",
            SecurePath::PRIVATE_FILE_MODE,
            |value: &&str| Ok::<String, FakeEncodeError>(format!("(token: \"{value}\")")),
        ))
        .unwrap();
        assert_eq!(
            fs::read_to_string(&ron_path).unwrap(),
            "(token: \"token-123\")"
        );
        #[cfg(unix)]
        assert_eq!(
            fs::metadata(&ron_path).unwrap().permissions().mode() & 0o777,
            0o600
        );

        let error = AtomicEncoded::try_from((json_path.as_path(), &"bad", |_: &&str| {
            Err::<Vec<u8>, FakeEncodeError>(FakeEncodeError("invalid payload"))
        }))
        .unwrap_err();
        assert!(matches!(
            error,
            FileCodecError::Encode(FakeEncodeError("invalid payload"))
        ));
        assert_eq!(
            fs::read_to_string(&json_path).unwrap(),
            "{\"label\":\"ok\",\"count\":7}"
        );
    }
}
