use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

use super::{
    CliBeforeStop, CliInstallService, CliRemoteList, CliRemotePair, CliRemoteRevoke,
    CliStartService, CliUninstallService, ConnectedLocalStream, DefaultManagedAgent,
    DetachedServiceChild, DetachedSpawnPrepared, EffectiveUid, EnteredRawStdin,
    LegacyAgentBootedOut, LocalReadTimeout, LocalWriteTimeout, LockedAuthorizationFile,
    ManagedAgentBootedOut, NonblockingLockFlags, RawStdinRead, ServiceLogsExecuted,
    ServiceRegistered, SocketProbe, StdinIsTty,
};
#[cfg(test)]
use super::{TestProcessAlive, TestProcessIdentity, TestProcessStateLabel, UnmanagedAgent};
use crate::DaemonBinary;
use crate::registry::{Backend, RegistrationError};

pub(crate) const SUPPORTS_SERVICE_CONTROL: bool = false;

pub(crate) struct LocalStream;

impl Read for LocalStream {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local service stream is not supported on this platform",
        ))
    }
}

impl Write for LocalStream {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local service stream is not supported on this platform",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local service stream is not supported on this platform",
        ))
    }
}

pub(crate) struct AuthFileLock;

pub(crate) struct RawStdinGuard;

pub(crate) struct ManagedAgent;

impl TryFrom<&Path> for SocketProbe {
    type Error = io::Error;

    fn try_from(_path: &Path) -> io::Result<Self> {
        Ok(Self(None))
    }
}

impl From<&mut OpenOptions> for NonblockingLockFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

impl TryFrom<&Path> for ConnectedLocalStream {
    type Error = io::Error;

    fn try_from(_path: &Path) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local service connection is not supported on this platform",
        ))
    }
}

impl TryFrom<(&Path, Duration)> for ConnectedLocalStream {
    type Error = io::Error;

    fn try_from((_path, _timeout): (&Path, Duration)) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local service connection is not supported on this platform",
        ))
    }
}

impl TryFrom<(&LocalStream, Option<Duration>)> for LocalReadTimeout {
    type Error = io::Error;

    fn try_from((_stream, _timeout): (&LocalStream, Option<Duration>)) -> io::Result<Self> {
        Ok(Self(()))
    }
}

impl TryFrom<(&LocalStream, Option<Duration>)> for LocalWriteTimeout {
    type Error = io::Error;

    fn try_from((_stream, _timeout): (&LocalStream, Option<Duration>)) -> io::Result<Self> {
        Ok(Self(()))
    }
}

impl TryFrom<&Path> for LockedAuthorizationFile {
    type Error = io::Error;

    fn try_from(_path: &Path) -> io::Result<Self> {
        Ok(Self(AuthFileLock))
    }
}

impl TryFrom<&Path> for DetachedServiceChild {
    type Error = io::Error;

    fn try_from(_binary: &Path) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "detached service spawn is not supported on this platform",
        ))
    }
}

impl From<()> for EffectiveUid {
    fn from((): ()) -> Self {
        Self(0)
    }
}

impl From<()> for StdinIsTty {
    fn from((): ()) -> Self {
        Self(false)
    }
}

impl TryFrom<()> for EnteredRawStdin {
    type Error = String;

    fn try_from((): ()) -> Result<Self, String> {
        Err("vmux session attach requires a Unix terminal".to_string())
    }
}

impl<'a> From<&'a RawStdinGuard> for RawStdinRead<'a> {
    fn from(_guard: &'a RawStdinGuard) -> Self {
        Self(Box::pin(async { None }))
    }
}

impl From<()> for DefaultManagedAgent {
    fn from((): ()) -> Self {
        Self(ManagedAgent)
    }
}

#[cfg(test)]
impl From<()> for UnmanagedAgent {
    fn from((): ()) -> Self {
        Self(ManagedAgent)
    }
}

impl TryFrom<&ManagedAgent> for ManagedAgentBootedOut {
    type Error = io::Error;

    fn try_from(_agent: &ManagedAgent) -> io::Result<Self> {
        Ok(Self(false))
    }
}

impl From<&DaemonBinary> for DetachedSpawnPrepared {
    fn from(_binary: &DaemonBinary) -> Self {
        Self(())
    }
}

impl TryFrom<(&Backend, &DaemonBinary)> for ServiceRegistered {
    type Error = RegistrationError;

    fn try_from((_backend, _binary): (&Backend, &DaemonBinary)) -> Result<Self, RegistrationError> {
        Ok(Self(()))
    }
}

impl From<&str> for LegacyAgentBootedOut {
    fn from(_label: &str) -> Self {
        Self(())
    }
}

impl TryFrom<(&Path, bool)> for ServiceLogsExecuted {
    type Error = io::Error;

    fn try_from((_log_path, _follow): (&Path, bool)) -> io::Result<Self> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "service logs command is not supported on this platform",
        ))
    }
}

impl TryFrom<()> for CliBeforeStop {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        Ok(Self(()))
    }
}

impl TryFrom<(fn() -> bool, fn() -> io::Result<()>)> for CliStartService {
    type Error = io::Error;

    fn try_from(
        (_is_live, _wait_live): (fn() -> bool, fn() -> io::Result<()>),
    ) -> io::Result<Self> {
        eprintln!("vmux service: launchd commands are macOS-only");
        Ok(Self(2))
    }
}

impl TryFrom<()> for CliInstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        eprintln!("vmux service: launchd commands are macOS-only");
        Ok(Self(2))
    }
}

impl TryFrom<()> for CliUninstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        eprintln!("vmux service: launchd commands are macOS-only");
        Ok(Self(2))
    }
}

impl TryFrom<bool> for CliRemotePair {
    type Error = io::Error;

    fn try_from(_reset: bool) -> io::Result<Self> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(Self(2))
    }
}

impl TryFrom<()> for CliRemoteList {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(Self(2))
    }
}

impl TryFrom<&str> for CliRemoteRevoke {
    type Error = io::Error;

    fn try_from(_client_id: &str) -> io::Result<Self> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(Self(2))
    }
}

#[cfg(test)]
impl From<u32> for TestProcessIdentity {
    fn from(_pid: u32) -> Self {
        Self(None)
    }
}

#[cfg(test)]
impl From<(u32, &Option<String>)> for TestProcessAlive {
    fn from((_pid, _identity): (u32, &Option<String>)) -> Self {
        Self(false)
    }
}

#[cfg(test)]
impl From<u32> for TestProcessStateLabel {
    fn from(_pid: u32) -> Self {
        Self("n/a".to_string())
    }
}
