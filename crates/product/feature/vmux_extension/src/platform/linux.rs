#[cfg(feature = "conformance")]
use std::path::{Path, PathBuf};

#[cfg(feature = "conformance")]
use super::ConformancePlatform;
use super::ExtensionPlatform;
#[cfg(feature = "conformance")]
use super::unix::UnixHost;

pub struct Host;

impl ExtensionPlatform for Host {
    const PLATFORM_NAME: &'static str = "linux";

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
        UnixHost::secure_directory(path)
    }

    fn secure_file(path: &Path) -> Result<(), String> {
        UnixHost::secure_file(path)
    }

    fn supports_process_signals() -> bool {
        true
    }

    fn terminate_process(pid: i32) -> Result<(), String> {
        UnixHost::signal_process(pid, libc::SIGTERM)
    }

    fn kill_process(pid: i32) -> Result<(), String> {
        UnixHost::signal_process(pid, libc::SIGKILL)
    }

    fn process_exists(pid: i32) -> bool {
        UnixHost::process_exists(pid)
    }
}
