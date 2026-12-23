#[cfg(feature = "conformance")]
use std::path::{Path, PathBuf};

#[cfg(feature = "conformance")]
use super::ConformancePlatform;
use super::ExtensionPlatform;
#[cfg(feature = "conformance")]
use super::unix;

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
        unix::UnixPath(path).secure_directory()
    }

    fn secure_file(path: &Path) -> Result<(), String> {
        unix::UnixPath(path).secure_file()
    }

    fn supports_process_signals() -> bool {
        true
    }

    fn terminate_process(pid: i32) -> Result<(), String> {
        unix::UnixProcess(pid).signal(libc::SIGTERM)
    }

    fn kill_process(pid: i32) -> Result<(), String> {
        unix::UnixProcess(pid).signal(libc::SIGKILL)
    }

    fn process_exists(pid: i32) -> bool {
        unix::UnixProcess(pid).exists()
    }
}
