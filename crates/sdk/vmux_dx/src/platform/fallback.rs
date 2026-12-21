use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;
#[cfg(feature = "development")]
use std::path::PathBuf;
use std::process::Command;
#[cfg(any(feature = "development", test))]
use std::process::ExitStatus;
use std::sync::atomic::{AtomicI32, Ordering};
#[cfg(feature = "development")]
use std::thread;
#[cfg(feature = "development")]
use std::time::Duration;

use super::DxPlatform;
use crate::Result;
#[cfg(feature = "development")]
use crate::bundle::BundlePlatform;
#[cfg(feature = "development")]
use crate::environment::Environment;
use crate::signals::Group;

static INTERRUPTED: AtomicI32 = AtomicI32::new(0);

#[cfg(feature = "development")]
pub(crate) struct RawTerminal;

pub(crate) struct Platform;

impl DxPlatform for Platform {
    fn is_macos() -> bool {
        false
    }

    #[cfg(feature = "development")]
    fn is_macos_arm64() -> bool {
        false
    }

    #[cfg(feature = "development")]
    fn bundle_default() -> BundlePlatform {
        BundlePlatform::Desktop
    }

    #[cfg(feature = "development")]
    fn cef_sdk_cache_dir(home: &Path, xdg_cache_home: Option<&Path>) -> PathBuf {
        xdg_cache_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".cache"))
            .join("vmux/cef-sdk")
    }

    #[cfg(feature = "development")]
    fn cef_helper_cache_dir(home: &Path, xdg_cache_home: Option<&Path>) -> PathBuf {
        xdg_cache_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".cache"))
            .join("vmux/cef-debug-render-process")
    }

    #[cfg(feature = "development")]
    fn tool_cache_dir(home: &Path, xdg_cache_home: Option<&Path>) -> PathBuf {
        xdg_cache_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".cache"))
            .join("vmux/tools")
    }

    #[cfg(feature = "development")]
    fn binaryen_home_dir(home: &Path, xdg_data_home: Option<&Path>) -> PathBuf {
        xdg_data_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".local/share"))
            .join(".dx")
    }

    #[cfg(feature = "development")]
    fn reset_data_base(_environment: &Environment) -> Result<PathBuf> {
        Ok(std::env::temp_dir().join("Vmux"))
    }

    #[cfg(feature = "development")]
    fn dioxus_release_asset() -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "dx-aarch64-unknown-linux-gnu.tar.gz"
        } else {
            "dx-x86_64-unknown-linux-gnu.tar.gz"
        }
    }

    #[cfg(feature = "development")]
    fn binaryen_architecture() -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "aarch64-linux"
        } else {
            "x86_64-linux"
        }
    }

    #[cfg(feature = "development")]
    fn tailwind_platform() -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "linux-arm64"
        } else {
            "linux-x64"
        }
    }

    #[cfg(feature = "development")]
    fn clone_dir_flags() -> &'static [&'static str] {
        &["--reflink=always", "-a"]
    }

    #[cfg(feature = "development")]
    fn clear_quarantine(_environment: &Environment, _cwd: &Path, _path: &Path) {}

    fn apply_nofollow_nonblock(_options: &mut OpenOptions) {}

    #[cfg(feature = "development")]
    fn apply_nonblock(_options: &mut OpenOptions) {}

    #[cfg(feature = "development")]
    fn apply_nonblock_cloexec(_options: &mut OpenOptions) {}

    #[cfg(feature = "development")]
    fn apply_create_mode(_options: &mut OpenOptions, _mode: u32) {}

    fn set_permissions_mode(_path: &Path, _mode: u32) -> io::Result<()> {
        Ok(())
    }

    fn set_file_permissions_mode(_file: &File, _mode: u32) -> io::Result<()> {
        Ok(())
    }

    #[cfg(feature = "development")]
    fn is_executable(_metadata: &Metadata) -> bool {
        true
    }

    #[cfg(feature = "development")]
    fn permissions_mode(_metadata: &Metadata) -> u32 {
        0o644
    }

    fn file_source_stats(_metadata: &Metadata) -> (u32, i128, i128) {
        (0o644, 0, 0)
    }

    fn create_symlink(_original: &Path, _link: &Path) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "symlinks require a Unix host",
        ))
    }

    #[cfg(feature = "development")]
    fn is_symlink_loop_error(_error: &io::Error) -> bool {
        false
    }

    fn configure_process_group(_command: &mut Command) {}

    #[cfg(any(feature = "development", test))]
    fn exit_status_signal(_status: ExitStatus) -> Option<i32> {
        None
    }

    fn child_exited(_pid: u32) -> io::Result<bool> {
        Ok(true)
    }

    #[cfg(feature = "development")]
    fn apply_download_rlimits(_command: &mut Command) {}

    #[cfg(feature = "development")]
    fn exec_replace(_command: &mut Command) -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "exec handoff requires a Unix host",
        )
    }

    #[cfg(any(feature = "development", test))]
    fn signal_active() -> bool {
        false
    }

    fn install_signal_handlers() -> Result<([usize; 3], usize)> {
        INTERRUPTED.store(0, Ordering::Release);
        Ok(([0; 3], 0))
    }

    fn restore_signal_handlers(_previous: [usize; 3], _installed: usize) {}

    fn terminate_all_children() {}

    fn track_signal_group(pid: u32) -> Group {
        Group {
            pid,
            slot: None,
            armed: true,
        }
    }

    fn disarm_signal_slot(_index: usize, _pid: u32) {}

    #[cfg(test)]
    fn is_signal_tracked(_pid: u32) -> bool {
        false
    }

    fn signal_pending() -> Option<i32> {
        let pending = INTERRUPTED.load(Ordering::Acquire);
        if pending == 0 { None } else { Some(pending) }
    }

    fn request_signal_interrupt() {
        INTERRUPTED.store(2, Ordering::Release);
    }

    #[cfg(feature = "development")]
    fn terminal_size() -> (u16, u16) {
        (80, 24)
    }

    #[cfg(feature = "development")]
    fn enter_raw_terminal() -> io::Result<RawTerminal> {
        Ok(RawTerminal)
    }

    #[cfg(feature = "development")]
    fn read_stdin_nonblocking(_buffer: &mut [u8]) -> io::Result<Option<usize>> {
        Ok(None)
    }

    #[cfg(feature = "development")]
    fn poll_stdin_ready(timeout_ms: i32) -> bool {
        thread::sleep(Duration::from_millis(timeout_ms.max(0) as u64));
        false
    }
}
