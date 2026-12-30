use std::error::Error;
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;
#[cfg(feature = "development")]
use std::path::PathBuf;

use vmux_job::process::{ProcessAlive, ProcessGroup};

use crate::Result;
use crate::execution::Failure;
use crate::signals::Group;

#[cfg(feature = "demo")]
pub(crate) mod demo;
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

pub struct Host;

#[cfg(all(
    feature = "development",
    not(any(target_os = "macos", target_os = "linux"))
))]
pub(crate) type RawTerminal = other::RawTerminal;
#[cfg(all(feature = "development", any(target_os = "macos", target_os = "linux")))]
pub(crate) type RawTerminal = unix::RawTerminal;

#[cfg(feature = "development")]
pub struct CefSdkCacheDir(pub PathBuf);

#[cfg(feature = "development")]
pub(crate) struct CefHelperCacheDir(pub(crate) PathBuf);

#[cfg(feature = "development")]
pub(crate) struct ToolCacheDir(pub(crate) PathBuf);

#[cfg(feature = "development")]
pub(crate) struct BinaryenHomeDir(pub(crate) PathBuf);

#[cfg(feature = "development")]
pub(crate) struct QuarantineCleared(pub(crate) ());

pub struct NofollowNonblock(pub ());

#[cfg(feature = "development")]
pub struct Nonblock(pub ());

#[cfg(feature = "development")]
pub(crate) struct NonblockCloexec(pub(crate) ());

#[cfg(feature = "development")]
pub struct CreateMode(pub ());

pub struct PermissionsModeSet(pub ());

pub struct FilePermissionsModeSet(pub ());

#[cfg(feature = "development")]
pub struct ExecutableFile(pub bool);

#[cfg(feature = "development")]
pub struct PermissionsMode(pub u32);

pub struct FileSourceStats(pub (u32, i128, i128));

pub struct SymlinkCreated(pub ());

#[cfg(feature = "development")]
pub(crate) struct SymlinkLoopError(pub(crate) bool);

pub struct ProcessGroupConfigured(pub ());

pub(crate) struct ExitStatusSignal(pub(crate) Option<i32>);

pub(crate) struct ChildExited(pub(crate) bool);

#[cfg(feature = "development")]
pub struct DownloadRlimits(pub ());

#[cfg(feature = "development")]
pub struct ExecReplaced(pub io::Error);

pub(crate) struct SignalHandlersInstalled(pub(crate) ([usize; 3], usize));

pub(crate) struct SignalHandlersRestored(pub(crate) ());

#[cfg(feature = "development")]
pub(crate) struct ChildrenTerminated(pub(crate) ());

pub(crate) struct TrackedSignalGroup(pub(crate) Group);

pub(crate) struct SignalSlotDisarmed(pub(crate) ());

#[cfg(test)]
pub(crate) struct SignalTracked(pub(crate) bool);

pub struct SignalPending(pub Option<i32>, pub bool);

#[cfg(feature = "development")]
pub(crate) struct SignalInterruptRequested(pub(crate) ());

#[cfg(feature = "development")]
pub(crate) struct TerminalSize(pub(crate) (u16, u16));

#[cfg(feature = "development")]
pub(crate) struct EnteredRawTerminal(pub(crate) RawTerminal);

#[cfg(feature = "development")]
pub(crate) struct StdinNonblockingRead(pub(crate) Option<usize>);

#[cfg(feature = "development")]
pub(crate) struct StdinReadyPoll(pub(crate) bool);

pub struct SignalAlive(pub bool);

impl From<u32> for SignalAlive {
    fn from(pid: u32) -> Self {
        Self(i32::try_from(pid).is_ok_and(|pid| ProcessAlive::from(pid).0))
    }
}

pub struct SignalGroupTerminated(pub ());

impl From<u32> for SignalGroupTerminated {
    fn from(pid: u32) -> Self {
        if let Ok(group) = ProcessGroup::try_from(pid) {
            let _ = <()>::try_from(&group);
        }
        Self(())
    }
}

pub struct SignalChecked(pub ());

impl TryFrom<()> for SignalChecked {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        SignalPending::from(())
            .0
            .map_or(Ok(Self(())), |signal| Err(Failure::from(signal).into()))
    }
}

pub struct OpenedReadNofollowNonblock(pub File);

impl TryFrom<&Path> for OpenedReadNofollowNonblock {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = NofollowNonblock::from(&mut options);
        options.open(path).map(Self)
    }
}

pub struct OpenedReadNofollowNonblockWithMetadata(pub (File, Metadata));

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
pub struct OpenedLockNofollow(pub File);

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
