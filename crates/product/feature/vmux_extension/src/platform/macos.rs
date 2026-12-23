#[cfg(feature = "conformance")]
use std::path::{Path, PathBuf};

#[cfg(feature = "conformance")]
use super::ConformancePlatform;
use super::ExtensionPlatform;
#[cfg(feature = "conformance")]
use super::unix;

pub struct Host;

impl ExtensionPlatform for Host {
    const PLATFORM_NAME: &'static str = "macos";

    fn supports_manager_page() -> bool {
        true
    }

    fn supports_native_popups() -> bool {
        true
    }
}

#[cfg(feature = "conformance")]
impl ConformancePlatform for Host {
    fn vmux_data_dir(home: &Path, suffix: &Path) -> PathBuf {
        home.join("Library/Application Support").join(suffix)
    }

    fn link_debug_cef_framework(home: &Path) -> Result<(), String> {
        let real_home = std::env::var_os("HOME").ok_or("HOME is not set")?;
        let source =
            PathBuf::from(real_home).join(".local/share/Chromium Embedded Framework.framework");
        if !source.is_dir() {
            return Err(format!(
                "CEF framework not found at {}; run make setup-cef",
                source.display()
            ));
        }
        let destination = home.join(".local/share/Chromium Embedded Framework.framework");
        let parent = destination.parent().ok_or("CEF link has no parent")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        std::os::unix::fs::symlink(source, destination).map_err(|error| error.to_string())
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
