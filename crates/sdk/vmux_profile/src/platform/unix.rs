#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::ffi::CString;
use std::fs::{File, OpenOptions, Permissions};
use std::io;
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::Path;
#[cfg(not(target_os = "macos"))]
use std::path::PathBuf;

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
