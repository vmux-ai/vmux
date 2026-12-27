#[cfg(feature = "conformance")]
use std::path::Path;

#[cfg(all(unix, feature = "conformance"))]
use super::unix;
#[cfg(feature = "conformance")]
use super::{
    DebugCefFrameworkLinked, ProcessExists, ProcessKilled, ProcessTerminated, VmuxDataDir,
};

pub const PLATFORM_NAME: &'static str = "unsupported";
pub const SUPPORTS_MANAGER_PAGE: bool = false;
pub const SUPPORTS_NATIVE_POPUPS: bool = false;

#[cfg(feature = "conformance")]
pub const SUPPORTS_PROCESS_SIGNALS: bool = cfg!(unix);

#[cfg(feature = "conformance")]
impl From<(&Path, &Path)> for VmuxDataDir {
    fn from((home, suffix): (&Path, &Path)) -> Self {
        Self(home.join("tmp").join(suffix))
    }
}

#[cfg(feature = "conformance")]
impl TryFrom<&Path> for DebugCefFrameworkLinked {
    type Error = String;

    fn try_from(_home: &Path) -> Result<Self, String> {
        Ok(Self(()))
    }
}

#[cfg(feature = "conformance")]
impl TryFrom<i32> for ProcessTerminated {
    type Error = String;

    fn try_from(pid: i32) -> Result<Self, String> {
        #[cfg(unix)]
        {
            unix::UnixProcess(pid).signal(libc::SIGTERM)?;
            Ok(Self(()))
        }
        #[cfg(not(unix))]
        {
            let _ = pid;
            Ok(Self(()))
        }
    }
}

#[cfg(feature = "conformance")]
impl TryFrom<i32> for ProcessKilled {
    type Error = String;

    fn try_from(pid: i32) -> Result<Self, String> {
        #[cfg(unix)]
        {
            unix::UnixProcess(pid).signal(libc::SIGKILL)?;
            Ok(Self(()))
        }
        #[cfg(not(unix))]
        {
            let _ = pid;
            Ok(Self(()))
        }
    }
}

#[cfg(feature = "conformance")]
impl From<i32> for ProcessExists {
    fn from(pid: i32) -> Self {
        #[cfg(unix)]
        {
            Self(unix::UnixProcess(pid).exists())
        }
        #[cfg(not(unix))]
        {
            let _ = pid;
            Self(false)
        }
    }
}
