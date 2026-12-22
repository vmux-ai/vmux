#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::ffi::CString;
use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, Read};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::Path;
#[cfg(not(target_os = "macos"))]
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub(super) struct UnixPlatform;

impl UnixPlatform {
    #[cfg(not(target_os = "macos"))]
    pub(super) fn xdg_data_base(home: PathBuf) -> PathBuf {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| home.join(".local/share"))
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    pub(super) fn remote_app_xdg_data_base() -> Option<PathBuf> {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })
    }

    pub(super) fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    pub(super) fn create_browser_profile_link(source: &Path, destination: &Path) -> io::Result<()> {
        let Some(name) = source.file_name() else {
            return Ok(());
        };
        std::os::unix::fs::symlink(name, destination)
    }

    pub(super) fn restrict_directory(path: &Path) -> io::Result<()> {
        std::fs::set_permissions(path, Permissions::from_mode(0o700))
    }

    pub(super) fn downgrade_lock_to_shared(file: &File) -> io::Result<bool> {
        loop {
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) };
            if rc == 0 {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(false);
            }
            return Err(error);
        }
    }

    pub(super) fn read_existing_account_envelope(
        context_dir: &Path,
        file_path: &Path,
    ) -> Result<Option<Vec<u8>>, String> {
        let parent = file_path.parent().ok_or("invalid credential path")?;
        for directory in [context_dir, parent] {
            match directory.symlink_metadata() {
                Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {}
                Ok(_) => return Err("credential directory must not be a symlink".into()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(error) => return Err(error.to_string()),
            }
        }
        let held = match OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(file_path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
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

    pub(super) fn acquire_account_lock(
        context_dir: &Path,
        lock_path: &Path,
    ) -> Result<File, String> {
        let parent = lock_path.parent().ok_or("invalid credential path")?;
        for path in [context_dir, parent] {
            if let Ok(metadata) = path.symlink_metadata()
                && (!metadata.is_dir() || metadata.file_type().is_symlink())
            {
                return Err("credential directory must not be a symlink".into());
            }
        }
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        std::fs::set_permissions(parent, Permissions::from_mode(0o700))
            .map_err(|error| error.to_string())?;
        let held = OpenOptions::new()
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
                    if error.kind() == io::ErrorKind::Interrupted =>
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

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(super) struct DirectoryAnchor {
    directory: File,
    name: CString,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl DirectoryAnchor {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation path has no parent directory",
            )
        })?;
        let file_name = path.file_name().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation path has no final component",
            )
        })?;
        let bytes = file_name.as_bytes();
        if bytes.is_empty() || bytes.contains(&b'/') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation name must be directory-relative",
            ));
        }
        let name = CString::new(bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "relocation name contains interior nul",
            )
        })?;
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC)
            .open(parent)?;
        Ok(Self { directory, name })
    }

    pub(super) fn raw_fd(&self) -> libc::c_int {
        self.directory.as_raw_fd()
    }

    pub(super) fn name_ptr(&self) -> *const libc::c_char {
        self.name.as_ptr()
    }
}
