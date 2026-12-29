use std::error::Error;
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

static INTERRUPTED: AtomicI32 = AtomicI32::new(0);

#[cfg(feature = "development")]
pub(crate) struct RawTerminal;

impl From<&mut OpenOptions> for NofollowNonblock {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<&mut OpenOptions> for Nonblock {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<&mut OpenOptions> for NonblockCloexec {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<(&mut OpenOptions, u32)> for CreateMode {
    fn from(_: (&mut OpenOptions, u32)) -> Self {
        Self(())
    }
}

impl TryFrom<(&Path, u32)> for PermissionsModeSet {
    type Error = io::Error;

    fn try_from(_: (&Path, u32)) -> io::Result<Self> {
        Ok(Self(()))
    }
}

impl TryFrom<(&File, u32)> for FilePermissionsModeSet {
    type Error = io::Error;

    fn try_from(_: (&File, u32)) -> io::Result<Self> {
        Ok(Self(()))
    }
}

#[cfg(feature = "development")]
impl From<&Metadata> for ExecutableFile {
    fn from(_metadata: &Metadata) -> Self {
        Self(true)
    }
}

#[cfg(feature = "development")]
impl From<&Metadata> for PermissionsMode {
    fn from(_metadata: &Metadata) -> Self {
        Self(0o644)
    }
}

impl From<&Metadata> for FileSourceStats {
    fn from(_metadata: &Metadata) -> Self {
        Self((0o644, 0, 0))
    }
}

impl TryFrom<(&Path, &Path)> for SymlinkCreated {
    type Error = io::Error;

    fn try_from(_: (&Path, &Path)) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "symlinks require a Unix host",
        ))
    }
}

#[cfg(feature = "development")]
impl From<&io::Error> for SymlinkLoopError {
    fn from(_error: &io::Error) -> Self {
        Self(false)
    }
}

impl From<&mut Command> for ProcessGroupConfigured {
    fn from(_command: &mut Command) -> Self {
        Self(())
    }
}

#[cfg(any(feature = "development", test))]
impl From<ExitStatus> for ExitStatusSignal {
    fn from(_status: ExitStatus) -> Self {
        Self(None)
    }
}

impl TryFrom<u32> for ChildExited {
    type Error = io::Error;

    fn try_from(_pid: u32) -> io::Result<Self> {
        Ok(Self(true))
    }
}

#[cfg(feature = "development")]
impl From<&mut Command> for DownloadRlimits {
    fn from(_command: &mut Command) -> Self {
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<&mut Command> for ExecReplaced {
    fn from(_command: &mut Command) -> Self {
        Self(io::Error::new(
            io::ErrorKind::Unsupported,
            "exec handoff requires a Unix host",
        ))
    }
}

impl TryFrom<()> for SignalHandlersInstalled {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from((): ()) -> Result<Self> {
        INTERRUPTED.store(0, Ordering::Release);
        Ok(Self(([0; 3], 0)))
    }
}

impl From<([usize; 3], usize)> for SignalHandlersRestored {
    fn from(_: ([usize; 3], usize)) -> Self {
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<()> for ChildrenTerminated {
    fn from((): ()) -> Self {
        Self(())
    }
}

impl From<u32> for TrackedSignalGroup {
    fn from(pid: u32) -> Self {
        Self(Group::from((pid, None)))
    }
}

impl From<(usize, u32)> for SignalSlotDisarmed {
    fn from(_: (usize, u32)) -> Self {
        Self(())
    }
}

#[cfg(test)]
impl From<u32> for SignalTracked {
    fn from(_pid: u32) -> Self {
        Self(false)
    }
}

impl From<()> for SignalPending {
    fn from((): ()) -> Self {
        let pending = INTERRUPTED.load(Ordering::Acquire);
        Self(if pending == 0 { None } else { Some(pending) }, false)
    }
}

#[cfg(feature = "development")]
impl From<()> for SignalInterruptRequested {
    fn from((): ()) -> Self {
        INTERRUPTED.store(2, Ordering::Release);
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<()> for TerminalSize {
    fn from((): ()) -> Self {
        Self((80, 24))
    }
}

#[cfg(feature = "development")]
impl TryFrom<()> for EnteredRawTerminal {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        Ok(Self(RawTerminal))
    }
}

#[cfg(feature = "development")]
impl TryFrom<&mut [u8]> for StdinNonblockingRead {
    type Error = io::Error;

    fn try_from(_buffer: &mut [u8]) -> io::Result<Self> {
        Ok(Self(None))
    }
}

#[cfg(feature = "development")]
impl From<i32> for StdinReadyPoll {
    fn from(timeout_ms: i32) -> Self {
        thread::sleep(Duration::from_millis(timeout_ms.max(0) as u64));
        Self(false)
    }
}
