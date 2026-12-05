use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "macos", all(test, unix)))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(any(target_os = "macos", all(test, unix)))]
static FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

pub(crate) struct ProfileFsDriver;

impl ProfileFsDriver {
    pub(crate) fn ensure_projects_dir(path: PathBuf) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&path)
            .map_err(|error| format!("failed to create projects directory: {error}"))?;
        path.canonicalize()
            .map_err(|error| format!("failed to resolve projects directory: {error}"))
    }

    pub(crate) fn ensure_dir_all(path: &Path) {
        let _ = std::fs::create_dir_all(path);
    }

    pub(crate) fn prepare_browser_profile(destination: &Path) -> std::io::Result<()> {
        if let Ok(metadata) = destination.symlink_metadata() {
            if metadata.file_type().is_symlink() && !destination.exists() {
                std::fs::remove_file(destination)?;
            } else {
                return Ok(());
            }
        }
        let Some(parent) = destination.parent() else {
            return Ok(());
        };
        if !parent.exists() {
            return Ok(());
        }
        let mut source = None;
        let mut newest = std::time::SystemTime::UNIX_EPOCH;
        for entry in std::fs::read_dir(parent)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir()
                || !entry.file_name().to_string_lossy().starts_with("local-")
            {
                continue;
            }
            let modified = entry.metadata()?.modified()?;
            if source.is_none() || modified > newest {
                newest = modified;
                source = Some(entry.path());
            }
        }
        if let Some(source) = source {
            #[cfg(unix)]
            std::os::unix::fs::symlink(source.file_name().unwrap(), destination)?;
            #[cfg(not(unix))]
            let _ = source;
        }
        Ok(())
    }

    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub(crate) fn directory_has_entries(path: &Path) -> bool {
        std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some())
    }

    pub(crate) fn read_optional(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn remove_optional(path: &Path) -> std::io::Result<()> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn write_restricted(path: &Path, bytes: &[u8]) -> Result<(), String> {
        let Some(parent) = path.parent() else {
            return Err("MCP credential path has no parent".to_string());
        };
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let mut options = std::fs::OpenOptions::new();
        options.create(true).truncate(true).write(true);
        #[cfg(unix)]
        {
            options.mode(0o600);
        }
        let mut file = options.open(path).map_err(|error| error.to_string())?;
        #[cfg(unix)]
        {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .map_err(|error| error.to_string())?;
        }
        file.write_all(bytes).map_err(|error| error.to_string())
    }

    #[cfg(any(target_os = "macos", all(test, unix)))]
    pub(crate) fn write_protected(root: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let Some(parent) = path.parent() else {
            return Err(std::io::Error::other(
                "Vmux Safe Storage path has no parent",
            ));
        };
        std::fs::create_dir_all(parent)?;
        Self::restrict_directory(root)?;
        Self::restrict_directory(parent)?;
        let sequence = FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("safe-storage");
        let temporary = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), sequence));
        let result = Self::write_temporary(&temporary, bytes)
            .and_then(|_| std::fs::rename(&temporary, path))
            .and_then(|_| std::fs::File::open(parent).and_then(|directory| directory.sync_all()));
        if result.is_err() {
            let _ = std::fs::remove_file(&temporary);
        }
        result
    }

    #[cfg(any(target_os = "macos", all(test, unix)))]
    fn write_temporary(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let mut options = std::fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    #[cfg(any(target_os = "macos", all(test, unix)))]
    fn restrict_directory(path: &Path) -> std::io::Result<()> {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
    }
}
