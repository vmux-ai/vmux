use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;
#[cfg(feature = "development")]
use std::path::PathBuf;
use std::process::Command;
#[cfg(any(feature = "development", test))]
use std::process::ExitStatus;

use super::DxPlatform;
#[cfg(feature = "development")]
use super::RawTerminal;
use super::unix::{UnixDxPlatform, UnixHost};
use crate::Result;
#[cfg(feature = "development")]
use crate::bundle::BundlePlatform;
#[cfg(feature = "development")]
use crate::environment::Environment;
use crate::signals::Group;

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
        BundlePlatform::Linux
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

    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        UnixHost::apply_nofollow_nonblock(options);
    }

    #[cfg(feature = "development")]
    fn apply_nonblock(options: &mut OpenOptions) {
        UnixHost::apply_nonblock(options);
    }

    #[cfg(feature = "development")]
    fn apply_nonblock_cloexec(options: &mut OpenOptions) {
        UnixHost::apply_nonblock_cloexec(options);
    }

    #[cfg(feature = "development")]
    fn apply_create_mode(options: &mut OpenOptions, mode: u32) {
        UnixHost::apply_create_mode(options, mode);
    }

    fn set_permissions_mode(path: &Path, mode: u32) -> io::Result<()> {
        UnixHost::set_permissions_mode(path, mode)
    }

    fn set_file_permissions_mode(file: &File, mode: u32) -> io::Result<()> {
        UnixHost::set_file_permissions_mode(file, mode)
    }

    #[cfg(feature = "development")]
    fn is_executable(metadata: &Metadata) -> bool {
        UnixHost::is_executable(metadata)
    }

    #[cfg(feature = "development")]
    fn permissions_mode(metadata: &Metadata) -> u32 {
        UnixHost::permissions_mode(metadata)
    }

    fn file_source_stats(metadata: &Metadata) -> (u32, i128, i128) {
        UnixHost::file_source_stats(metadata)
    }

    fn create_symlink(original: &Path, link: &Path) -> io::Result<()> {
        UnixHost::create_symlink(original, link)
    }

    #[cfg(feature = "development")]
    fn is_symlink_loop_error(error: &io::Error) -> bool {
        UnixHost::is_symlink_loop_error(error)
    }

    fn configure_process_group(command: &mut Command) {
        UnixHost::configure_process_group(command);
    }

    #[cfg(any(feature = "development", test))]
    fn exit_status_signal(status: ExitStatus) -> Option<i32> {
        UnixHost::exit_status_signal(status)
    }

    fn child_exited(pid: u32) -> io::Result<bool> {
        UnixHost::child_exited(pid)
    }

    #[cfg(feature = "development")]
    fn apply_download_rlimits(command: &mut Command) {
        UnixHost::apply_download_rlimits(command);
    }

    #[cfg(feature = "development")]
    fn exec_replace(command: &mut Command) -> io::Error {
        UnixHost::exec_replace(command)
    }

    #[cfg(any(feature = "development", test))]
    fn signal_active() -> bool {
        UnixHost::signal_active()
    }

    fn install_signal_handlers() -> Result<([usize; 3], usize)> {
        UnixHost::install_signal_handlers()
    }

    fn restore_signal_handlers(previous: [usize; 3], installed: usize) {
        UnixHost::restore_signal_handlers(previous, installed);
    }

    fn terminate_all_children() {
        UnixHost::terminate_all_children();
    }

    fn track_signal_group(pid: u32) -> Group {
        UnixHost::track_signal_group(pid)
    }

    fn disarm_signal_slot(index: usize, pid: u32) {
        UnixHost::disarm_signal_slot(index, pid);
    }

    #[cfg(test)]
    fn is_signal_tracked(pid: u32) -> bool {
        UnixHost::is_signal_tracked(pid)
    }

    fn signal_pending() -> Option<i32> {
        UnixHost::signal_pending()
    }

    fn request_signal_interrupt() {
        UnixHost::request_signal_interrupt();
    }

    #[cfg(feature = "development")]
    fn terminal_size() -> (u16, u16) {
        UnixHost::terminal_size()
    }

    #[cfg(feature = "development")]
    fn enter_raw_terminal() -> io::Result<RawTerminal> {
        UnixHost::enter_raw_terminal()
    }

    #[cfg(feature = "development")]
    fn read_stdin_nonblocking(buffer: &mut [u8]) -> io::Result<Option<usize>> {
        UnixHost::read_stdin_nonblocking(buffer)
    }

    #[cfg(feature = "development")]
    fn poll_stdin_ready(timeout_ms: i32) -> bool {
        UnixHost::poll_stdin_ready(timeout_ms)
    }
}
