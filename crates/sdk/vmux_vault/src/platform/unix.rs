use std::ffi::OsStr;
use std::fs::{self, Metadata};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{self as unix_fs, PermissionsExt};
use std::path::Path;
use std::process::Command;

use super::{CreatedSymlink, FileMode, HostDeviceName, SymlinkTarget};

impl From<&Metadata> for FileMode {
    fn from(metadata: &Metadata) -> Self {
        Self(metadata.permissions().mode() & 0o777)
    }
}

impl TryFrom<&Path> for SymlinkTarget {
    type Error = String;

    fn try_from(path: &Path) -> Result<Self, String> {
        Ok(Self(
            fs::read_link(path)
                .map_err(|error| error.to_string())?
                .as_os_str()
                .as_bytes()
                .to_vec(),
        ))
    }
}

impl TryFrom<(&Path, &[u8])> for CreatedSymlink {
    type Error = String;

    fn try_from((path, target): (&Path, &[u8])) -> Result<Self, String> {
        unix_fs::symlink(OsStr::from_bytes(target), path)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

impl From<()> for HostDeviceName {
    fn from((): ()) -> Self {
        Self(
            Command::new("/bin/hostname")
                .output()
                .ok()
                .filter(|output| output.status.success())
                .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
                .filter(|device| !device.is_empty()),
        )
    }
}
