use std::fs::OpenOptions;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

pub(crate) struct SpaceFsIo;

impl SpaceFsIo {
    const MAX_STORE_BYTES: u64 = 64 * 1024 * 1024;

    pub(crate) fn read_dir_entries(dir: &Path) -> Vec<(String, PathBuf, bool)> {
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

    pub(crate) fn read(path: &Path) -> std::io::Result<Vec<u8>> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
        let file = options.open(path)?;
        let meta = file.metadata()?;
        if !meta.file_type().is_file() || meta.len() > Self::MAX_STORE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "workspace store path must be a regular file within size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        file.take(Self::MAX_STORE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > Self::MAX_STORE_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "workspace store exceeds size limit",
            ));
        }
        Ok(bytes)
    }

    pub(crate) fn read_to_string(path: &Path) -> std::io::Result<String> {
        let bytes = Self::read(path)?;
        String::from_utf8(bytes)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))
    }

    pub(crate) fn copy_backup_if_missing(source: &Path, backup: &Path) -> std::io::Result<()> {
        if !std::fs::symlink_metadata(source).is_ok_and(|meta| meta.file_type().is_file())
            || std::fs::symlink_metadata(backup).is_ok()
        {
            return Ok(());
        }
        let bytes = Self::read(source)?;
        vmux_path::AtomicFile::write(backup, &bytes)
    }

    pub(crate) fn write(path: &Path, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
        vmux_path::AtomicFile::write(path, contents.as_ref())
    }

    pub(crate) fn write_snapshot(path: &Path, data: &str) -> std::io::Result<()> {
        vmux_path::AtomicFile::write(path, data.as_bytes())
    }

    pub(crate) fn backup_for_reset(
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
                #[cfg(unix)]
                if let Some(parent) = backup.parent() {
                    std::fs::File::open(parent)?.sync_all()?;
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
