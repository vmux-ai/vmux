use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;
#[cfg(feature = "development")]
use std::path::PathBuf;

use crate::Result;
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

pub(crate) struct Host;

#[cfg(all(
    feature = "development",
    not(any(target_os = "macos", target_os = "linux"))
))]
pub(crate) type RawTerminal = other::RawTerminal;
#[cfg(all(feature = "development", any(target_os = "macos", target_os = "linux")))]
pub(crate) type RawTerminal = unix::RawTerminal;

#[cfg(feature = "development")]
pub(crate) struct CefSdkCacheDir(pub(crate) PathBuf);

#[cfg(feature = "development")]
pub(crate) struct CefHelperCacheDir(pub(crate) PathBuf);

#[cfg(feature = "development")]
pub(crate) struct ToolCacheDir(pub(crate) PathBuf);

#[cfg(feature = "development")]
pub(crate) struct BinaryenHomeDir(pub(crate) PathBuf);

#[cfg(feature = "development")]
pub(crate) struct QuarantineCleared(pub(crate) ());

pub(crate) struct NofollowNonblock(pub(crate) ());

#[cfg(feature = "development")]
pub(crate) struct Nonblock(pub(crate) ());

#[cfg(feature = "development")]
pub(crate) struct NonblockCloexec(pub(crate) ());

#[cfg(feature = "development")]
pub(crate) struct CreateMode(pub(crate) ());

pub(crate) struct PermissionsModeSet(pub(crate) ());

pub(crate) struct FilePermissionsModeSet(pub(crate) ());

#[cfg(feature = "development")]
pub(crate) struct ExecutableFile(pub(crate) bool);

#[cfg(feature = "development")]
pub(crate) struct PermissionsMode(pub(crate) u32);

pub(crate) struct FileSourceStats(pub(crate) (u32, i128, i128));

pub(crate) struct SymlinkCreated(pub(crate) ());

#[cfg(feature = "development")]
pub(crate) struct SymlinkLoopError(pub(crate) bool);

pub(crate) struct ProcessGroupConfigured(pub(crate) ());

#[cfg(any(feature = "development", test))]
pub(crate) struct ExitStatusSignal(pub(crate) Option<i32>);

pub(crate) struct ChildExited(pub(crate) bool);

#[cfg(feature = "development")]
pub(crate) struct DownloadRlimits(pub(crate) ());

#[cfg(feature = "development")]
pub(crate) struct ExecReplaced(pub(crate) io::Error);

pub(crate) struct SignalHandlersInstalled(pub(crate) ([usize; 3], usize));

pub(crate) struct SignalHandlersRestored(pub(crate) ());

pub(crate) struct ChildrenTerminated(pub(crate) ());

pub(crate) struct TrackedSignalGroup(pub(crate) Group);

pub(crate) struct SignalSlotDisarmed(pub(crate) ());

#[cfg(test)]
pub(crate) struct SignalTracked(pub(crate) bool);

pub(crate) struct SignalPending(pub(crate) Option<i32>, pub(crate) bool);

pub(crate) struct SignalInterruptRequested(pub(crate) ());

#[cfg(feature = "development")]
pub(crate) struct TerminalSize(pub(crate) (u16, u16));

#[cfg(feature = "development")]
pub(crate) struct EnteredRawTerminal(pub(crate) RawTerminal);

#[cfg(feature = "development")]
pub(crate) struct StdinNonblockingRead(pub(crate) Option<usize>);

#[cfg(feature = "development")]
pub(crate) struct StdinReadyPoll(pub(crate) bool);

#[cfg(any(feature = "development", test))]
pub(crate) struct SignalAlive(pub(crate) bool);

#[cfg(any(feature = "development", test))]
impl From<u32> for SignalAlive {
    fn from(pid: u32) -> Self {
        Self(i32::try_from(pid).is_ok_and(vmux_job::process::ProcessGroup::alive))
    }
}

pub(crate) struct SignalGroupTerminated(pub(crate) ());

impl From<u32> for SignalGroupTerminated {
    fn from(pid: u32) -> Self {
        vmux_job::process::ProcessGroup::kill_pid(pid);
        Self(())
    }
}

pub(crate) struct SignalChecked(pub(crate) ());

impl TryFrom<()> for SignalChecked {
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        SignalPending::from(()).0.map_or(Ok(Self(())), |signal| {
            Err(Failure::interrupted(signal).into())
        })
    }
}

pub(crate) struct OpenedReadNofollowNonblock(pub(crate) File);

impl TryFrom<&Path> for OpenedReadNofollowNonblock {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = NofollowNonblock::from(&mut options);
        options.open(path).map(Self)
    }
}

pub(crate) struct OpenedReadNofollowNonblockWithMetadata(pub(crate) (File, Metadata));

impl TryFrom<&Path> for OpenedReadNofollowNonblockWithMetadata {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let file = OpenedReadNofollowNonblock::try_from(path)?.0;
        let metadata = file.metadata()?;
        Ok(Self((file, metadata)))
    }
}

#[cfg(feature = "development")]
pub(crate) struct OpenedReadNonblockCloexecWithMetadata(pub(crate) (File, Metadata));

#[cfg(feature = "development")]
impl TryFrom<&Path> for OpenedReadNonblockCloexecWithMetadata {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = NonblockCloexec::from(&mut options);
        let file = options.open(path)?;
        let metadata = file.metadata()?;
        Ok(Self((file, metadata)))
    }
}

#[cfg(feature = "development")]
pub(crate) struct OpenedLockNofollow(pub(crate) File);

#[cfg(feature = "development")]
impl TryFrom<&Path> for OpenedLockNofollow {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.create(true).write(true).truncate(false);
        let _ = NofollowNonblock::from(&mut options);
        let file = options.open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "lock path must be a regular file",
            ));
        }
        Ok(Self(file))
    }
}
