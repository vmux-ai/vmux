use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub(crate) trait SpacePlatform {
    const MAX_STORE_BYTES: u64 = 64 * 1024 * 1024;

    fn sync_dir(dir: &Path) -> std::io::Result<()>;

    fn read_dir_entries(dir: &Path) -> Vec<(String, PathBuf, bool)> {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            out.push((name, entry.path(), kind.is_dir()));
        }
        out
    }

    fn read(path: &Path) -> std::io::Result<Vec<u8>> {
        vmux_path::BoundedFile::read_following_symlinks(path, Self::MAX_STORE_BYTES)
    }

    fn read_to_string(path: &Path) -> std::io::Result<String> {
        vmux_path::BoundedFile::read_following_symlinks_to_string(path, Self::MAX_STORE_BYTES)
    }

    fn copy_backup_if_missing(source: &Path, backup: &Path) -> std::io::Result<()> {
        if !std::fs::symlink_metadata(source).is_ok_and(|meta| meta.file_type().is_file())
            || std::fs::symlink_metadata(backup).is_ok()
        {
            return Ok(());
        }
        let bytes = Self::read(source)?;
        vmux_path::AtomicFile::write(backup, &bytes)
    }

    fn write(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        vmux_path::AtomicFile::write(path, contents.as_ref())
    }

    fn write_snapshot(path: &Path, data: &str) -> std::io::Result<()> {
        vmux_path::AtomicFile::write(path, data.as_bytes())
    }

    fn backup_for_reset(
        path: &Path,
        store_version_path: &Path,
        schema_version: u32,
    ) -> std::io::Result<PathBuf> {
        let store_bytes = Self::read(path)?;
        let version_bytes = match Self::read(store_version_path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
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
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            };
            let mut version_backup: Option<PathBuf> = None;
            let result = (|| -> std::io::Result<()> {
                std::io::Write::write_all(&mut destination, &store_bytes)?;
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
                    std::io::Write::write_all(&mut version_dest, version_bytes)?;
                    version_dest.sync_all()?;
                }
                if let Some(parent) = backup.parent() {
                    Self::sync_dir(parent)?;
                }
                std::fs::remove_file(path)?;
                Ok(())
            })();
            if let Err(error) = result {
                let _ = std::fs::remove_file(&backup);
                if let Some(target) = version_backup {
                    let _ = std::fs::remove_file(target);
                }
                return Err(error);
            }
            return Ok(backup);
        }
        unreachable!()
    }
}
