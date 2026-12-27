use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use vmux_path::{AtomicFile, BoundedFile};

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

const MAX_STORE_BYTES: u64 = 64 * 1024 * 1024;

pub(crate) struct SyncedDir(pub(crate) ());

pub(crate) struct DirEntries(pub(crate) Vec<(String, PathBuf, bool)>);

impl From<&Path> for DirEntries {
    fn from(dir: &Path) -> Self {
        let Ok(entries) = fs::read_dir(dir) else {
            return Self(Vec::new());
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            out.push((name, entry.path(), kind.is_dir()));
        }
        Self(out)
    }
}

pub(crate) struct StoreBytes(pub(crate) Vec<u8>);

impl TryFrom<&Path> for StoreBytes {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        BoundedFile::read_following_symlinks(path, MAX_STORE_BYTES).map(Self)
    }
}

pub(crate) struct StoreText(pub(crate) String);

impl TryFrom<&Path> for StoreText {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        BoundedFile::read_following_symlinks_to_string(path, MAX_STORE_BYTES).map(Self)
    }
}

pub(crate) struct BackupCopied(pub(crate) ());

impl TryFrom<(&Path, &Path)> for BackupCopied {
    type Error = io::Error;

    fn try_from((source, backup): (&Path, &Path)) -> io::Result<Self> {
        if !fs::symlink_metadata(source).is_ok_and(|meta| meta.file_type().is_file())
            || fs::symlink_metadata(backup).is_ok()
        {
            return Ok(Self(()));
        }
        let bytes = StoreBytes::try_from(source)?.0;
        AtomicFile::write(backup, &bytes)?;
        Ok(Self(()))
    }
}

pub(crate) struct WrittenStoreFile(pub(crate) ());

impl TryFrom<(&Path, &str)> for WrittenStoreFile {
    type Error = io::Error;

    fn try_from((path, data): (&Path, &str)) -> io::Result<Self> {
        AtomicFile::write(path, data.as_bytes())?;
        Ok(Self(()))
    }
}

pub(crate) struct ResetBackupPath(pub(crate) PathBuf);

impl TryFrom<(&Path, &Path, u32)> for ResetBackupPath {
    type Error = io::Error;

    fn try_from(
        (path, store_version_path, schema_version): (&Path, &Path, u32),
    ) -> io::Result<Self> {
        let store_bytes = StoreBytes::try_from(path)?.0;
        let version_bytes = match StoreBytes::try_from(store_version_path) {
            Ok(StoreBytes(bytes)) => Some(bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        for sequence in 0.. {
            let backup = path.with_extension(format!("ron.pre-v{schema_version}.{sequence}"));
            let mut destination = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&backup)
            {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            let mut version_backup: Option<PathBuf> = None;
            let result = (|| -> io::Result<()> {
                destination.write_all(&store_bytes)?;
                destination.sync_all()?;
                if let Some(version_bytes) = &version_bytes {
                    let mut name = backup.as_os_str().to_owned();
                    name.push(".version");
                    let target = PathBuf::from(name);
                    let mut version_dest = OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&target)?;
                    version_backup = Some(target);
                    version_dest.write_all(version_bytes)?;
                    version_dest.sync_all()?;
                }
                if let Some(parent) = backup.parent() {
                    let _ = SyncedDir::try_from(parent)?;
                }
                fs::remove_file(path)?;
                Ok(())
            })();
            if let Err(error) = result {
                let _ = fs::remove_file(&backup);
                if let Some(target) = version_backup {
                    let _ = fs::remove_file(target);
                }
                return Err(error);
            }
            return Ok(Self(backup));
        }
        unreachable!()
    }
}
