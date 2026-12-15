use std::path::Path;

use serde::Serialize;
use serde::de::DeserializeOwned;

pub(crate) struct CredentialsFile;

impl CredentialsFile {
    const MAX_CREDENTIALS_BYTES: u64 = 64 * 1024;

    pub(crate) fn read(path: &Path) -> Result<Option<String>, String> {
        vmux_path::BoundedFile::read_optional_regular_to_string(path, Self::MAX_CREDENTIALS_BYTES)
            .map_err(|error| error.to_string())
    }

    pub(crate) fn load_ron_or_migrate_json<T: DeserializeOwned + Serialize>(
        path: &Path,
    ) -> Result<Option<T>, String> {
        if let Some(raw) = Self::read(path)? {
            return ron::from_str(&raw)
                .map(Some)
                .map_err(|error| error.to_string());
        }
        if path.extension().and_then(|ext| ext.to_str()) != Some("ron") {
            return Ok(None);
        }
        let _lock = CredentialsFileIo(path).lock()?;
        if let Some(raw) = Self::read(path)? {
            return ron::from_str(&raw)
                .map(Some)
                .map_err(|error| error.to_string());
        }
        let legacy = path.with_extension("json");
        let Some(raw) = Self::read(&legacy)? else {
            return Ok(None);
        };
        let parsed = match serde_json::from_str::<T>(&raw) {
            Ok(parsed) => parsed,
            Err(error) => {
                tracing::warn!(
                    "failed to migrate legacy pairing file {}: {error}; leaving untouched",
                    legacy.display()
                );
                return Ok(None);
            }
        };
        if CredentialsFileIo(path).write_ron_unlocked(&parsed).is_ok() {
            let mut backup = legacy.as_os_str().to_os_string();
            backup.push(".migrated");
            let _ = std::fs::rename(&legacy, Path::new(&backup));
        }
        Ok(Some(parsed))
    }

    pub(crate) fn remove(path: &Path) -> Result<(), String> {
        let _lock = CredentialsFileIo(path).lock()?;
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

pub(crate) struct CredentialsFileIo<'a>(pub(crate) &'a Path);

impl CredentialsFileIo<'_> {
    fn lock(&self) -> Result<std::fs::File, String> {
        let parent = self
            .0
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let name = self
            .0
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("pairing");
        let file = vmux_path::FileLock::open_regular(parent.join(format!(".{name}.lock")))
            .map_err(|error| error.to_string())?;
        vmux_path::FileLock::lock_exclusive(&file).map_err(|error| error.to_string())?;
        Ok(file)
    }

    pub(crate) fn save_ron<T: Serialize>(&self, value: &T) -> Result<(), String> {
        let _lock = self.lock()?;
        self.write_ron_unlocked(value)
    }

    fn write_ron_unlocked<T: Serialize>(&self, value: &T) -> Result<(), String> {
        let body = format!(
            "{}\n",
            ron::ser::to_string_pretty(
                value,
                ron::ser::PrettyConfig::new()
                    .struct_names(false)
                    .separate_tuple_members(true),
            )
            .map_err(|error| error.to_string())?
        );
        vmux_path::AtomicFile::write_private(self.0, body.as_bytes())
            .map_err(|error| error.to_string())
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
