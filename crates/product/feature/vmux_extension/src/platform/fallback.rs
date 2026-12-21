#[cfg(feature = "conformance")]
use std::path::{Path, PathBuf};

#[cfg(feature = "conformance")]
use super::ConformancePlatform;
use super::ExtensionPlatform;
#[cfg(all(unix, feature = "conformance"))]
use super::unix::UnixHost;

pub struct Host;

impl ExtensionPlatform for Host {
    const PLATFORM_NAME: &'static str = "unsupported";

    fn supports_manager_page() -> bool {
        false
    }

    fn supports_native_popups() -> bool {
        false
    }
}

#[cfg(feature = "conformance")]
impl ConformancePlatform for Host {
    fn vmux_data_dir(home: &Path, suffix: &Path) -> PathBuf {
        home.join("tmp").join(suffix)
    }

    fn link_debug_cef_framework(_home: &Path) -> Result<(), String> {
        Ok(())
    }

    fn secure_directory(path: &Path) -> Result<(), String> {
        #[cfg(unix)]
        {
            UnixHost::secure_directory(path)
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(())
        }
    }

    fn secure_file(path: &Path) -> Result<(), String> {
        #[cfg(unix)]
        {
            UnixHost::secure_file(path)
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(())
        }
    }

    fn supports_process_signals() -> bool {
        cfg!(unix)
    }

    fn terminate_process(pid: i32) -> Result<(), String> {
        #[cfg(unix)]
        {
            UnixHost::signal_process(pid, libc::SIGTERM)
        }
        #[cfg(not(unix))]
        {
            let _ = pid;
            Ok(())
        }
    }

    fn kill_process(pid: i32) -> Result<(), String> {
        #[cfg(unix)]
        {
            UnixHost::signal_process(pid, libc::SIGKILL)
        }
        #[cfg(not(unix))]
        {
            let _ = pid;
            Ok(())
        }
    }

    fn process_exists(pid: i32) -> bool {
        #[cfg(unix)]
        {
            UnixHost::process_exists(pid)
        }
        #[cfg(not(unix))]
        {
            let _ = pid;
            false
        }
    }
}
