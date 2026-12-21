use std::fs::{File, Metadata, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
#[cfg(any(feature = "development", test))]
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::Command;
#[cfg(any(feature = "development", test))]
use std::process::ExitStatus;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::Result;
use crate::signals::Group;

const MAX_CHILD_GROUPS: usize = 128;
static CHILD_GROUPS: [AtomicI32; MAX_CHILD_GROUPS] =
    [const { AtomicI32::new(0) }; MAX_CHILD_GROUPS];
static INTERRUPTED: AtomicI32 = AtomicI32::new(0);
const KINDS: [i32; 3] = [1, 2, 15];

#[cfg(feature = "development")]
pub(crate) struct RawTerminal(libc::termios);

#[cfg(feature = "development")]
impl Drop for RawTerminal {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.0);
        }
    }
}

pub(super) struct UnixHost;

pub(super) trait UnixDxPlatform {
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

    extern "C" fn forward(kind: i32);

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

impl UnixDxPlatform for UnixHost {
    fn apply_nofollow_nonblock(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    #[cfg(feature = "development")]
    fn apply_nonblock(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK);
    }

    #[cfg(feature = "development")]
    fn apply_nonblock_cloexec(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
    }

    #[cfg(feature = "development")]
    fn apply_create_mode(options: &mut OpenOptions, mode: u32) {
        options.mode(mode);
    }

    fn set_permissions_mode(path: &Path, mode: u32) -> io::Result<()> {
        std::fs::set_permissions(path, Permissions::from_mode(mode))
    }

    fn set_file_permissions_mode(file: &File, mode: u32) -> io::Result<()> {
        file.set_permissions(Permissions::from_mode(mode))
    }

    #[cfg(feature = "development")]
    fn is_executable(metadata: &Metadata) -> bool {
        metadata.permissions().mode() & 0o111 != 0
    }

    #[cfg(feature = "development")]
    fn permissions_mode(metadata: &Metadata) -> u32 {
        metadata.permissions().mode()
    }

    fn file_source_stats(metadata: &Metadata) -> (u32, i128, i128) {
        (
            metadata.mode(),
            metadata.atime() as i128 * 1_000_000_000 + metadata.atime_nsec() as i128,
            metadata.mtime() as i128 * 1_000_000_000 + metadata.mtime_nsec() as i128,
        )
    }

    fn create_symlink(original: &Path, link: &Path) -> io::Result<()> {
        std::os::unix::fs::symlink(original, link)
    }

    #[cfg(feature = "development")]
    fn is_symlink_loop_error(error: &io::Error) -> bool {
        error.raw_os_error() == Some(libc::ELOOP)
    }

    fn configure_process_group(command: &mut Command) {
        command.process_group(0);
    }

    #[cfg(any(feature = "development", test))]
    fn exit_status_signal(status: ExitStatus) -> Option<i32> {
        status.signal()
    }

    fn child_exited(pid: u32) -> io::Result<bool> {
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                pid as libc::id_t,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result != 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                return Ok(false);
            }
            return Err(error);
        }
        Ok(unsafe { info.si_pid() } != 0)
    }

    #[cfg(feature = "development")]
    fn apply_download_rlimits(command: &mut Command) {
        unsafe {
            command.pre_exec(|| {
                let size = libc::rlimit {
                    rlim_cur: 64 * 1024 * 1024,
                    rlim_max: 64 * 1024 * 1024,
                };
                let core = libc::rlimit {
                    rlim_cur: 0,
                    rlim_max: 0,
                };
                if libc::setrlimit(libc::RLIMIT_FSIZE, &size) != 0
                    || libc::setrlimit(libc::RLIMIT_CORE, &core) != 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    #[cfg(feature = "development")]
    fn exec_replace(command: &mut Command) -> io::Error {
        command.exec()
    }

    extern "C" fn forward(kind: i32) {
        INTERRUPTED.store(kind, Ordering::Release);
        for slot in &CHILD_GROUPS {
            let group = slot.load(Ordering::Acquire);
            if group > 0 {
                unsafe {
                    libc::kill(-group, kind);
                }
            }
        }
    }

    #[cfg(any(feature = "development", test))]
    fn signal_active() -> bool {
        CHILD_GROUPS.iter().any(|s| s.load(Ordering::Acquire) > 0)
    }

    fn install_signal_handlers() -> Result<([usize; 3], usize)> {
        for slot in &CHILD_GROUPS {
            slot.store(0, Ordering::Release);
        }
        INTERRUPTED.store(0, Ordering::Release);
        let mut previous = [0; 3];
        let mut installed = 0;
        for (index, kind) in KINDS.into_iter().enumerate() {
            let prior = unsafe { libc::signal(kind, Self::forward as *const () as usize) };
            if prior == libc::SIG_ERR {
                Self::restore_signal_handlers(previous, installed);
                return Err(io::Error::last_os_error().into());
            }
            previous[index] = prior;
            installed += 1;
        }
        Ok((previous, installed))
    }

    fn restore_signal_handlers(previous: [usize; 3], installed: usize) {
        for (index, kind) in KINDS.into_iter().enumerate().take(installed) {
            unsafe {
                libc::signal(kind, previous[index]);
            }
        }
    }

    fn terminate_all_children() {
        for slot in &CHILD_GROUPS {
            let group = slot.load(Ordering::Acquire);
            if group > 0 {
                unsafe {
                    libc::kill(-group, 15);
                }
            }
        }
    }

    fn track_signal_group(pid: u32) -> Group {
        let pgid = i32::try_from(pid).unwrap_or(0);
        let mut slot_index = None;
        if pgid > 0 {
            for (index, slot) in CHILD_GROUPS.iter().enumerate() {
                if slot
                    .compare_exchange(0, pgid, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
                {
                    slot_index = Some(index);
                    break;
                }
            }
        }
        let pending = INTERRUPTED.load(Ordering::Acquire);
        if pending != 0 && pgid > 0 {
            unsafe {
                libc::kill(-pgid, pending);
            }
        }
        Group {
            pid,
            slot: slot_index,
            armed: true,
        }
    }

    fn disarm_signal_slot(index: usize, pid: u32) {
        if let Ok(pgid) = i32::try_from(pid) {
            let _ =
                CHILD_GROUPS[index].compare_exchange(pgid, 0, Ordering::AcqRel, Ordering::Acquire);
        }
    }

    #[cfg(test)]
    fn is_signal_tracked(pid: u32) -> bool {
        CHILD_GROUPS
            .iter()
            .any(|slot| slot.load(Ordering::Acquire) == pid as i32)
    }

    fn signal_pending() -> Option<i32> {
        let pending = INTERRUPTED.load(Ordering::Acquire);
        if pending == 0 { None } else { Some(pending) }
    }

    fn request_signal_interrupt() {
        Self::forward(2);
    }

    #[cfg(feature = "development")]
    fn terminal_size() -> (u16, u16) {
        let mut size = libc::winsize {
            ws_row: 0,
            ws_col: 0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let status = unsafe { libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, &mut size) };
        if status == 0 && size.ws_col > 0 && size.ws_row > 0 {
            (size.ws_col, size.ws_row)
        } else {
            (80, 24)
        }
    }

    #[cfg(feature = "development")]
    fn enter_raw_terminal() -> io::Result<RawTerminal> {
        let mut original = unsafe { std::mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut original) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut raw = original;
        raw.c_iflag &= !libc::IXON;
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::IEXTEN);
        raw.c_cc[libc::VMIN] = 0;
        raw.c_cc[libc::VTIME] = 0;
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(RawTerminal(original))
    }

    #[cfg(feature = "development")]
    fn read_stdin_nonblocking(buffer: &mut [u8]) -> io::Result<Option<usize>> {
        let mut pollfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pollfd, 1, 0) };
        if ready <= 0 || (pollfd.revents & libc::POLLIN) == 0 {
            return Ok(None);
        }
        let count = unsafe {
            libc::read(
                libc::STDIN_FILENO,
                buffer.as_mut_ptr().cast::<libc::c_void>(),
                buffer.len(),
            )
        };
        if count < 0 {
            let error = io::Error::last_os_error();
            if matches!(
                error.kind(),
                io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
            ) {
                return Ok(None);
            }
            return Err(error);
        }
        Ok(Some(count as usize))
    }

    #[cfg(feature = "development")]
    fn poll_stdin_ready(timeout_ms: i32) -> bool {
        let mut pfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let _ = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        (pfd.revents & libc::POLLIN) != 0
    }
}
