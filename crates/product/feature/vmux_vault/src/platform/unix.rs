use std::ffi::OsStr;
use std::fs::{DirBuilder, Metadata, OpenOptions};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::process::Command;

pub(super) struct UnixPlatform;

impl UnixPlatform {
    pub(super) fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW | libc::O_CLOEXEC);
    }

    pub(super) fn create_private_dir(path: &Path) -> Result<(), String> {
        DirBuilder::new()
            .mode(0o700)
            .create(path)
            .map_err(|error| error.to_string())
    }

    pub(super) fn apply_private_file_mode(options: &mut OpenOptions) {
        options.mode(0o600);
    }

    pub(super) fn file_mode(metadata: &Metadata) -> u32 {
        metadata.permissions().mode() & 0o777
    }

    pub(super) fn symlink_target(path: &Path) -> Result<Vec<u8>, String> {
        Ok(std::fs::read_link(path)
            .map_err(|error| error.to_string())?
            .as_os_str()
            .as_bytes()
            .to_vec())
    }

    pub(super) fn create_symlink(path: &Path, target: &[u8]) -> Result<(), String> {
        std::os::unix::fs::symlink(OsStr::from_bytes(target), path)
            .map_err(|error| error.to_string())
    }

    pub(super) fn hostname() -> Option<String> {
        Command::new("/bin/hostname")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
            .filter(|device| !device.is_empty())
    }
}
