#[cfg(feature = "conformance")]
use std::fs;
#[cfg(feature = "conformance")]
use std::os::unix::fs::symlink;
#[cfg(feature = "conformance")]
use std::path::{Path, PathBuf};

#[cfg(feature = "conformance")]
use vmux_path::UserHome;

#[cfg(feature = "conformance")]
use super::unix;
#[cfg(feature = "conformance")]
use super::{
    DebugCefFrameworkLinked, ProcessExists, ProcessKilled, ProcessTerminated, VmuxDataDir,
};

pub const PLATFORM_NAME: &str = "macos";
pub const SUPPORTS_MANAGER_PAGE: bool = true;
pub const SUPPORTS_NATIVE_POPUPS: bool = true;

#[cfg(feature = "conformance")]
pub const SUPPORTS_PROCESS_SIGNALS: bool = true;

#[cfg(feature = "conformance")]
impl From<(&Path, &Path)> for VmuxDataDir {
    fn from((home, suffix): (&Path, &Path)) -> Self {
        Self(home.join("Library/Application Support").join(suffix))
    }
}

#[cfg(feature = "conformance")]
impl TryFrom<&Path> for DebugCefFrameworkLinked {
    type Error = String;

    fn try_from(home: &Path) -> Result<Self, String> {
        let real_home = UserHome::try_from(())
            .ok()
            .map(PathBuf::from)
            .ok_or("HOME is not set")?;
        let source = real_home.join(".local/share/Chromium Embedded Framework.framework");
        if !source.is_dir() {
            return Err(format!(
                "CEF framework not found at {}; run make setup-cef",
                source.display()
            ));
        }
        let destination = home.join(".local/share/Chromium Embedded Framework.framework");
        let parent = destination.parent().ok_or("CEF link has no parent")?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        symlink(source, destination).map_err(|error| error.to_string())?;
        Ok(Self(()))
    }
}

#[cfg(feature = "conformance")]
impl TryFrom<i32> for ProcessTerminated {
    type Error = String;

    fn try_from(pid: i32) -> Result<Self, String> {
        let _ = unix::UnixProcess::try_from((pid, libc::SIGTERM))?;
        Ok(Self(()))
    }
}

#[cfg(feature = "conformance")]
impl TryFrom<i32> for ProcessKilled {
    type Error = String;

    fn try_from(pid: i32) -> Result<Self, String> {
        let _ = unix::UnixProcess::try_from((pid, libc::SIGKILL))?;
        Ok(Self(()))
    }
}

#[cfg(feature = "conformance")]
impl From<i32> for ProcessExists {
    fn from(pid: i32) -> Self {
        Self(bool::from(unix::UnixProcess(pid)))
    }
}
