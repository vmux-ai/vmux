#[cfg(feature = "conformance")]
use std::path::{Path, PathBuf};

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub use fallback::Host;
#[cfg(target_os = "linux")]
pub use linux::Host;
#[cfg(target_os = "macos")]
pub use macos::Host;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, feature = "conformance"))]
mod unix;

pub trait ExtensionPlatform {
    const PLATFORM_NAME: &'static str;

    fn supports_manager_page() -> bool;

    fn supports_native_popups() -> bool;
}

#[cfg(feature = "conformance")]
pub trait ConformancePlatform {
    fn vmux_data_dir(home: &Path, suffix: &Path) -> PathBuf;

    fn link_debug_cef_framework(home: &Path) -> Result<(), String>;

    fn secure_directory(path: &Path) -> Result<(), String>;

    fn secure_file(path: &Path) -> Result<(), String>;

    fn supports_process_signals() -> bool;

    fn terminate_process(pid: i32) -> Result<(), String>;

    fn kill_process(pid: i32) -> Result<(), String>;

    fn process_exists(pid: i32) -> bool;
}
