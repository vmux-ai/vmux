use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;
#[cfg(feature = "development")]
use std::path::PathBuf;
use std::process::Command;
#[cfg(any(feature = "development", test))]
use std::process::ExitStatus;

use crate::Result;
#[cfg(feature = "development")]
use crate::bundle::BundlePlatform;
#[cfg(feature = "development")]
use crate::environment::Environment;
use crate::execution::Failure;
use crate::signals::Group;

pub(crate) use fs::PlatformFs;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
mod fs;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) type Host = fallback::Platform;
#[cfg(target_os = "linux")]
pub(crate) type Host = linux::Platform;
#[cfg(target_os = "macos")]
pub(crate) type Host = macos::Platform;
#[cfg(target_os = "windows")]
pub(crate) type Host = windows::Platform;

#[cfg(all(
    feature = "development",
    not(any(target_os = "macos", target_os = "linux", target_os = "windows"))
))]
pub(crate) type RawTerminal = fallback::RawTerminal;
#[cfg(all(feature = "development", any(target_os = "macos", target_os = "linux")))]
pub(crate) type RawTerminal = unix::RawTerminal;
#[cfg(all(feature = "development", target_os = "windows"))]
pub(crate) type RawTerminal = windows::RawTerminal;

pub(crate) trait DxPlatform {
    fn is_macos() -> bool;

    #[cfg(feature = "development")]
    fn is_macos_arm64() -> bool;

    #[cfg(feature = "development")]
    fn bundle_default() -> BundlePlatform;

    #[cfg(feature = "development")]
    fn cef_sdk_cache_dir(home: &Path, xdg_cache_home: Option<&Path>) -> PathBuf;

    #[cfg(feature = "development")]
    fn cef_helper_cache_dir(home: &Path, xdg_cache_home: Option<&Path>) -> PathBuf;

    #[cfg(feature = "development")]
    fn tool_cache_dir(home: &Path, xdg_cache_home: Option<&Path>) -> PathBuf;

    #[cfg(feature = "development")]
    fn binaryen_home_dir(home: &Path, xdg_data_home: Option<&Path>) -> PathBuf;

    #[cfg(feature = "development")]
    fn reset_data_base(environment: &Environment) -> Result<PathBuf>;

    #[cfg(feature = "development")]
    fn dioxus_release_asset() -> &'static str;

    #[cfg(feature = "development")]
    fn binaryen_architecture() -> &'static str;

    #[cfg(feature = "development")]
    fn tailwind_platform() -> &'static str;

    #[cfg(feature = "development")]
    fn clone_dir_flags() -> &'static [&'static str];

    #[cfg(feature = "development")]
    fn clear_quarantine(environment: &Environment, cwd: &Path, path: &Path);

    fn apply_nofollow_nonblock(options: &mut OpenOptions);

    #[cfg(feature = "development")]
    fn apply_nonblock(options: &mut OpenOptions);

    #[cfg(feature = "development")]
    fn apply_nonblock_cloexec(options: &mut OpenOptions);

    #[cfg(feature = "development")]
    fn apply_create_mode(options: &mut OpenOptions, mode: u32);

    fn set_permissions_mode(path: &Path, mode: u32) -> io::Result<()>;

    fn set_file_permissions_mode(file: &File, mode: u32) -> io::Result<()>;

    #[cfg(feature = "development")]
    fn is_executable(metadata: &Metadata) -> bool;

    #[cfg(feature = "development")]
    fn permissions_mode(metadata: &Metadata) -> u32;

    fn file_source_stats(metadata: &Metadata) -> (u32, i128, i128);

    fn create_symlink(original: &Path, link: &Path) -> io::Result<()>;

    #[cfg(feature = "development")]
    fn is_symlink_loop_error(error: &io::Error) -> bool;

    fn configure_process_group(command: &mut Command);

    #[cfg(any(feature = "development", test))]
    fn exit_status_signal(status: ExitStatus) -> Option<i32>;

    fn child_exited(pid: u32) -> io::Result<bool>;

    #[cfg(feature = "development")]
    fn apply_download_rlimits(command: &mut Command);

    #[cfg(feature = "development")]
    fn exec_replace(command: &mut Command) -> io::Error;

    #[cfg(any(feature = "development", test))]
    fn signal_active() -> bool;

    fn install_signal_handlers() -> Result<([usize; 3], usize)>;

    fn restore_signal_handlers(previous: [usize; 3], installed: usize);

    fn terminate_all_children();

    fn track_signal_group(pid: u32) -> Group;

    fn disarm_signal_slot(index: usize, pid: u32);

    #[cfg(test)]
    fn is_signal_tracked(pid: u32) -> bool;

    fn signal_pending() -> Option<i32>;

    fn request_signal_interrupt();

    #[cfg(any(feature = "development", test))]
    fn signal_alive(pid: u32) -> bool {
        i32::try_from(pid).is_ok_and(vmux_job::process::ProcessGroup::alive)
    }

    fn terminate_signal_group(pid: u32) {
        vmux_job::process::ProcessGroup::kill_pid(pid);
    }

    fn check_signal() -> Result<()> {
        Self::signal_pending().map_or(Ok(()), |signal| Err(Failure::interrupted(signal).into()))
    }

    #[cfg(feature = "development")]
    fn terminal_size() -> (u16, u16);

    #[cfg(feature = "development")]
    fn enter_raw_terminal() -> io::Result<RawTerminal>;

    #[cfg(feature = "development")]
    fn read_stdin_nonblocking(buffer: &mut [u8]) -> io::Result<Option<usize>>;

    #[cfg(feature = "development")]
    fn poll_stdin_ready(timeout_ms: i32) -> bool;
}
