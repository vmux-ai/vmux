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

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod other;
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
    not(any(target_os = "macos", target_os = "linux"))
))]
pub(crate) type RawTerminal = other::RawTerminal;
#[cfg(all(feature = "development", any(target_os = "macos", target_os = "linux")))]
pub(crate) type RawTerminal = unix::RawTerminal;

pub(super) trait DxOsPlatform {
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

    #[cfg(feature = "development")]
    fn terminal_size() -> (u16, u16);

    #[cfg(feature = "development")]
    fn enter_raw_terminal() -> io::Result<RawTerminal>;

    #[cfg(feature = "development")]
    fn read_stdin_nonblocking(buffer: &mut [u8]) -> io::Result<Option<usize>>;

    #[cfg(feature = "development")]
    fn poll_stdin_ready(timeout_ms: i32) -> bool;
}

pub(crate) trait DxPlatform: DxOsPlatform {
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

    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        <Self as DxOsPlatform>::apply_nofollow_nonblock(options);
    }

    #[cfg(feature = "development")]
    fn apply_nonblock(options: &mut OpenOptions) {
        <Self as DxOsPlatform>::apply_nonblock(options);
    }

    #[cfg(feature = "development")]
    fn apply_create_mode(options: &mut OpenOptions, mode: u32) {
        <Self as DxOsPlatform>::apply_create_mode(options, mode);
    }

    fn set_permissions_mode(path: &Path, mode: u32) -> io::Result<()> {
        <Self as DxOsPlatform>::set_permissions_mode(path, mode)
    }

    fn set_file_permissions_mode(file: &File, mode: u32) -> io::Result<()> {
        <Self as DxOsPlatform>::set_file_permissions_mode(file, mode)
    }

    #[cfg(feature = "development")]
    fn is_executable(metadata: &Metadata) -> bool {
        <Self as DxOsPlatform>::is_executable(metadata)
    }

    #[cfg(feature = "development")]
    fn permissions_mode(metadata: &Metadata) -> u32 {
        <Self as DxOsPlatform>::permissions_mode(metadata)
    }

    fn file_source_stats(metadata: &Metadata) -> (u32, i128, i128) {
        <Self as DxOsPlatform>::file_source_stats(metadata)
    }

    fn create_symlink(original: &Path, link: &Path) -> io::Result<()> {
        <Self as DxOsPlatform>::create_symlink(original, link)
    }

    #[cfg(feature = "development")]
    fn is_symlink_loop_error(error: &io::Error) -> bool {
        <Self as DxOsPlatform>::is_symlink_loop_error(error)
    }

    fn configure_process_group(command: &mut Command) {
        <Self as DxOsPlatform>::configure_process_group(command);
    }

    #[cfg(any(feature = "development", test))]
    fn exit_status_signal(status: ExitStatus) -> Option<i32> {
        <Self as DxOsPlatform>::exit_status_signal(status)
    }

    fn child_exited(pid: u32) -> io::Result<bool> {
        <Self as DxOsPlatform>::child_exited(pid)
    }

    #[cfg(feature = "development")]
    fn apply_download_rlimits(command: &mut Command) {
        <Self as DxOsPlatform>::apply_download_rlimits(command);
    }

    #[cfg(feature = "development")]
    fn exec_replace(command: &mut Command) -> io::Error {
        <Self as DxOsPlatform>::exec_replace(command)
    }

    #[cfg(any(feature = "development", test))]
    fn signal_active() -> bool {
        <Self as DxOsPlatform>::signal_active()
    }

    fn install_signal_handlers() -> Result<([usize; 3], usize)> {
        <Self as DxOsPlatform>::install_signal_handlers()
    }

    fn restore_signal_handlers(previous: [usize; 3], installed: usize) {
        <Self as DxOsPlatform>::restore_signal_handlers(previous, installed);
    }

    fn terminate_all_children() {
        <Self as DxOsPlatform>::terminate_all_children();
    }

    fn track_signal_group(pid: u32) -> Group {
        <Self as DxOsPlatform>::track_signal_group(pid)
    }

    fn disarm_signal_slot(index: usize, pid: u32) {
        <Self as DxOsPlatform>::disarm_signal_slot(index, pid);
    }

    #[cfg(test)]
    fn is_signal_tracked(pid: u32) -> bool {
        <Self as DxOsPlatform>::is_signal_tracked(pid)
    }

    fn signal_pending() -> Option<i32> {
        <Self as DxOsPlatform>::signal_pending()
    }

    fn request_signal_interrupt() {
        <Self as DxOsPlatform>::request_signal_interrupt();
    }

    #[cfg(any(feature = "development", test))]
    fn signal_alive(pid: u32) -> bool {
        i32::try_from(pid).is_ok_and(vmux_job::process::ProcessGroup::alive)
    }

    fn terminate_signal_group(pid: u32) {
        vmux_job::process::ProcessGroup::kill_pid(pid);
    }

    fn check_signal() -> Result<()> {
        <Self as DxOsPlatform>::signal_pending()
            .map_or(Ok(()), |signal| Err(Failure::interrupted(signal).into()))
    }

    #[cfg(feature = "development")]
    fn terminal_size() -> (u16, u16) {
        <Self as DxOsPlatform>::terminal_size()
    }

    #[cfg(feature = "development")]
    fn enter_raw_terminal() -> io::Result<RawTerminal> {
        <Self as DxOsPlatform>::enter_raw_terminal()
    }

    #[cfg(feature = "development")]
    fn read_stdin_nonblocking(buffer: &mut [u8]) -> io::Result<Option<usize>> {
        <Self as DxOsPlatform>::read_stdin_nonblocking(buffer)
    }

    #[cfg(feature = "development")]
    fn poll_stdin_ready(timeout_ms: i32) -> bool {
        <Self as DxOsPlatform>::poll_stdin_ready(timeout_ms)
    }

    fn open_read_nofollow_nonblock(path: impl AsRef<Path>) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true);
        <Self as DxOsPlatform>::apply_nofollow_nonblock(&mut options);
        options.open(path)
    }

    fn open_read_nofollow_nonblock_with_metadata(
        path: impl AsRef<Path>,
    ) -> io::Result<(File, Metadata)> {
        let file = <Self as DxPlatform>::open_read_nofollow_nonblock(path)?;
        let metadata = file.metadata()?;
        Ok((file, metadata))
    }

    #[cfg(feature = "development")]
    fn open_read_nonblock_cloexec_with_metadata(
        path: impl AsRef<Path>,
    ) -> io::Result<(File, Metadata)> {
        let mut options = OpenOptions::new();
        options.read(true);
        <Self as DxOsPlatform>::apply_nonblock_cloexec(&mut options);
        let file = options.open(path)?;
        let metadata = file.metadata()?;
        Ok((file, metadata))
    }

    #[cfg(feature = "development")]
    fn open_lock_nofollow(path: impl AsRef<Path>) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(false);
        <Self as DxOsPlatform>::apply_nofollow_nonblock(&mut options);
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "lock path must be a regular file",
            ));
        }
        Ok(file)
    }
}
