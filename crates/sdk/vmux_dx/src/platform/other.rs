use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;
use std::process::Command;
#[cfg(any(feature = "development", test))]
use std::process::ExitStatus;
use std::sync::atomic::{AtomicI32, Ordering};
#[cfg(feature = "development")]
use std::thread;
#[cfg(feature = "development")]
use std::time::Duration;

use super::DxOsPlatform;
use crate::Result;
use crate::signals::Group;

static INTERRUPTED: AtomicI32 = AtomicI32::new(0);

#[cfg(feature = "development")]
pub(crate) struct RawTerminal;

impl DxOsPlatform for super::Host {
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
