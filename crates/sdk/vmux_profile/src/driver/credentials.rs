use std::fs::File;
use std::io::Read;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::{Duration, Instant};

pub(crate) struct AccountCredentialsFsDriver;

impl AccountCredentialsFsDriver {
    pub(crate) fn read_existing_envelope(
        context_dir: &Path,
        file_path: &Path,
    ) -> Result<Option<Vec<u8>>, String> {
        let parent = file_path.parent().ok_or("invalid credential path")?;
        for directory in [context_dir, parent] {
            match directory.symlink_metadata() {
                Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
                Ok(_) => return Err("credential directory must not be a symlink".into()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error.to_string()),
            }
        }
        let held = match std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(file_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let metadata = held.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() || metadata.len() > 4096 {
            return Err("invalid encrypted account credential file".into());
        }
        let mut envelope = Vec::new();
        held.take(4097)
            .read_to_end(&mut envelope)
            .map_err(|error| error.to_string())?;
        if envelope.len() > 4096 {
            return Err("invalid encrypted account credential file".into());
        }
        Ok(Some(envelope))
    }

    pub(crate) fn acquire_lock(context_dir: &Path, lock_path: &Path) -> Result<File, String> {
        let parent = lock_path.parent().ok_or("invalid credential path")?;
        for path in [context_dir, parent] {
            if let Ok(metadata) = path.symlink_metadata()
                && (!metadata.is_dir() || metadata.file_type().is_symlink())
            {
                return Err("credential directory must not be a symlink".into());
            }
        }
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| error.to_string())?;
        let held = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(lock_path)
            .map_err(|error| error.to_string())?;
        if !held
            .metadata()
            .map_err(|error| error.to_string())?
            .is_file()
        {
            return Err("invalid credential lock file".into());
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match held.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::Error(error))
                    if error.kind() == std::io::ErrorKind::Interrupted =>
                {
                    continue;
                }
                Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        Ok(held)
    }
}
