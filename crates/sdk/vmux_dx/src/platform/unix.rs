use std::error::Error;
use std::fs::{self, File, Metadata, OpenOptions, Permissions};
use std::io;
use std::mem;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::os::unix::process::CommandExt;
#[cfg(any(feature = "development", test))]
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::Command;
#[cfg(any(feature = "development", test))]
use std::process::ExitStatus;
use std::sync::atomic::{AtomicI32, Ordering};

#[cfg(any(feature = "development", test))]
use super::ExitStatusSignal;
#[cfg(test)]
use super::SignalTracked;
use super::{
    ChildExited, FilePermissionsModeSet, FileSourceStats, NofollowNonblock, PermissionsModeSet,
    ProcessGroupConfigured, SignalHandlersInstalled, SignalHandlersRestored, SignalPending,
    SignalSlotDisarmed, SymlinkCreated, TrackedSignalGroup,
};
#[cfg(feature = "development")]
use super::{
    ChildrenTerminated, CreateMode, DownloadRlimits, EnteredRawTerminal, ExecReplaced,
    ExecutableFile, Nonblock, NonblockCloexec, PermissionsMode, SignalInterruptRequested,
    StdinNonblockingRead, StdinReadyPoll, SymlinkLoopError, TerminalSize,
};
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

impl From<&mut OpenOptions> for NofollowNonblock {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<&mut OpenOptions> for Nonblock {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NONBLOCK);
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<&mut OpenOptions> for NonblockCloexec {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC);
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<(&mut OpenOptions, u32)> for CreateMode {
    fn from((options, mode): (&mut OpenOptions, u32)) -> Self {
        options.mode(mode);
        Self(())
    }
}

impl TryFrom<(&Path, u32)> for PermissionsModeSet {
    type Error = io::Error;

    fn try_from((path, mode): (&Path, u32)) -> io::Result<Self> {
        fs::set_permissions(path, Permissions::from_mode(mode))?;
        Ok(Self(()))
    }
}

impl TryFrom<(&File, u32)> for FilePermissionsModeSet {
    type Error = io::Error;

    fn try_from((file, mode): (&File, u32)) -> io::Result<Self> {
        file.set_permissions(Permissions::from_mode(mode))?;
        Ok(Self(()))
    }
}

#[cfg(feature = "development")]
impl From<&Metadata> for ExecutableFile {
    fn from(metadata: &Metadata) -> Self {
        Self(metadata.permissions().mode() & 0o111 != 0)
    }
}

#[cfg(feature = "development")]
impl From<&Metadata> for PermissionsMode {
    fn from(metadata: &Metadata) -> Self {
        Self(metadata.permissions().mode())
    }
}

impl From<&Metadata> for FileSourceStats {
    fn from(metadata: &Metadata) -> Self {
        Self((
            metadata.mode(),
            metadata.atime() as i128 * 1_000_000_000 + metadata.atime_nsec() as i128,
            metadata.mtime() as i128 * 1_000_000_000 + metadata.mtime_nsec() as i128,
        ))
    }
}

impl TryFrom<(&Path, &Path)> for SymlinkCreated {
    type Error = io::Error;

    fn try_from((original, link): (&Path, &Path)) -> io::Result<Self> {
        symlink(original, link)?;
        Ok(Self(()))
    }
}

#[cfg(feature = "development")]
impl From<&io::Error> for SymlinkLoopError {
    fn from(error: &io::Error) -> Self {
        Self(error.raw_os_error() == Some(libc::ELOOP))
    }
}

impl From<&mut Command> for ProcessGroupConfigured {
    fn from(command: &mut Command) -> Self {
        command.process_group(0);
        Self(())
    }
}

#[cfg(any(feature = "development", test))]
impl From<ExitStatus> for ExitStatusSignal {
    fn from(status: ExitStatus) -> Self {
        Self(status.signal())
    }
}

impl TryFrom<u32> for ChildExited {
    type Error = io::Error;

    fn try_from(pid: u32) -> io::Result<Self> {
        let mut info: libc::siginfo_t = unsafe { mem::zeroed() };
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
                return Ok(Self(false));
            }
            return Err(error);
        }
        Ok(Self(unsafe { info.si_pid() } != 0))
    }
}

#[cfg(feature = "development")]
impl From<&mut Command> for DownloadRlimits {
    fn from(command: &mut Command) -> Self {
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
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<&mut Command> for ExecReplaced {
    fn from(command: &mut Command) -> Self {
        Self(command.exec())
    }
}

impl TryFrom<()> for SignalHandlersInstalled {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        for slot in &CHILD_GROUPS {
            slot.store(0, Ordering::Release);
        }
        INTERRUPTED.store(0, Ordering::Release);
        let mut previous = [0; 3];
        let mut installed = 0;
        for (index, kind) in KINDS.into_iter().enumerate() {
            let prior = unsafe { libc::signal(kind, forward as *const () as usize) };
            if prior == libc::SIG_ERR {
                let _ = SignalHandlersRestored::from((previous, installed));
                return Err(io::Error::last_os_error().into());
            }
            previous[index] = prior;
            installed += 1;
        }
        Ok(Self((previous, installed)))
    }
}

impl From<([usize; 3], usize)> for SignalHandlersRestored {
    fn from((previous, installed): ([usize; 3], usize)) -> Self {
        for (index, kind) in KINDS.into_iter().enumerate().take(installed) {
            unsafe {
                libc::signal(kind, previous[index]);
            }
        }
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<()> for ChildrenTerminated {
    fn from((): ()) -> Self {
        for slot in &CHILD_GROUPS {
            let group = slot.load(Ordering::Acquire);
            if group > 0 {
                unsafe {
                    libc::kill(-group, 15);
                }
            }
        }
        Self(())
    }
}

impl From<u32> for TrackedSignalGroup {
    fn from(pid: u32) -> Self {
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
        Self(Group::from((pid, slot_index)))
    }
}

impl From<(usize, u32)> for SignalSlotDisarmed {
    fn from((index, pid): (usize, u32)) -> Self {
        if let Ok(pgid) = i32::try_from(pid) {
            let _ =
                CHILD_GROUPS[index].compare_exchange(pgid, 0, Ordering::AcqRel, Ordering::Acquire);
        }
        Self(())
    }
}

#[cfg(test)]
impl From<u32> for SignalTracked {
    fn from(pid: u32) -> Self {
        Self(
            CHILD_GROUPS
                .iter()
                .any(|slot| slot.load(Ordering::Acquire) == pid as i32),
        )
    }
}

impl From<()> for SignalPending {
    fn from((): ()) -> Self {
        let pending = INTERRUPTED.load(Ordering::Acquire);
        let active = CHILD_GROUPS.iter().any(|s| s.load(Ordering::Acquire) > 0);
        Self(if pending == 0 { None } else { Some(pending) }, active)
    }
}

#[cfg(feature = "development")]
impl From<()> for SignalInterruptRequested {
    fn from((): ()) -> Self {
        forward(2);
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<()> for TerminalSize {
    fn from((): ()) -> Self {
        let mut size = libc::winsize {
            ws_row: 0,
            ws_col: 0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let status = unsafe { libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, &mut size) };
        Self(if status == 0 && size.ws_col > 0 && size.ws_row > 0 {
            (size.ws_col, size.ws_row)
        } else {
            (80, 24)
        })
    }
}

#[cfg(feature = "development")]
impl TryFrom<()> for EnteredRawTerminal {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let mut original = unsafe { mem::zeroed::<libc::termios>() };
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
        Ok(Self(RawTerminal(original)))
    }
}

#[cfg(feature = "development")]
impl TryFrom<&mut [u8]> for StdinNonblockingRead {
    type Error = io::Error;

    fn try_from(buffer: &mut [u8]) -> io::Result<Self> {
        let mut pollfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pollfd, 1, 0) };
        if ready <= 0 || (pollfd.revents & libc::POLLIN) == 0 {
            return Ok(Self(None));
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
                return Ok(Self(None));
            }
            return Err(error);
        }
        Ok(Self(Some(count as usize)))
    }
}

#[cfg(feature = "development")]
impl From<i32> for StdinReadyPoll {
    fn from(timeout_ms: i32) -> Self {
        let mut pfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let _ = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        Self((pfd.revents & libc::POLLIN) != 0)
    }
}
