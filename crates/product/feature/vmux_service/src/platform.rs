use std::future::Future;
#[cfg(not(target_os = "windows"))]
use std::io;
use std::pin::Pin;
use std::process::Child;

#[cfg(not(target_os = "windows"))]
use vmux_process::{ProcessSignal, ProcessSignalError, SignalDelivery};

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::{
    AuthFileLock, LocalStream, ManagedAgent, RawStdinGuard, SUPPORTS_SERVICE_CONTROL,
};
#[cfg(target_os = "linux")]
pub(crate) use linux::{ManagedAgent, SUPPORTS_SERVICE_CONTROL};
#[cfg(target_os = "macos")]
pub(crate) use macos::{ManagedAgent, SUPPORTS_SERVICE_CONTROL};
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) use std::os::unix::net::UnixStream as LocalStream;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) use unix::{AuthFileLock, RawStdinGuard};
#[cfg(target_os = "windows")]
pub(crate) use windows::{
    AuthFileLock, LocalStream, ManagedAgent, RawStdinGuard, SUPPORTS_SERVICE_CONTROL,
};

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(target_os = "macos")]
pub mod sm_app_service;
#[cfg(not(target_os = "macos"))]
pub mod sm_app_service {}
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod unix;
#[cfg(any(target_os = "windows", test))]
mod windows;

pub(crate) struct SocketProbe(pub(crate) Option<bool>);

pub(crate) struct NonblockingLockFlags(pub(crate) ());

pub(crate) struct ConnectedLocalStream(pub(crate) LocalStream);

pub(crate) struct LocalReadTimeout(pub(crate) ());

pub(crate) struct LocalWriteTimeout(pub(crate) ());

pub(crate) struct LockedAuthorizationFile(pub(crate) AuthFileLock);

pub(crate) struct DetachedServiceChild(pub(crate) Child);

pub(crate) struct EffectiveUid(pub(crate) u32);

pub(crate) struct ProcessAlive(pub(crate) bool);

pub(crate) struct ProcessTerminated(pub(crate) ());

pub(crate) struct ProcessKilled(pub(crate) ());

#[cfg(not(target_os = "windows"))]
type SignalFn = fn(u32) -> Result<SignalDelivery, ProcessSignalError>;

#[cfg(not(target_os = "windows"))]
impl From<i32> for ProcessAlive {
    fn from(pid: i32) -> Self {
        Self(u32::try_from(pid).is_ok_and(ProcessSignal::is_alive))
    }
}

#[cfg(not(target_os = "windows"))]
struct ProcessSignaled(());

#[cfg(not(target_os = "windows"))]
impl TryFrom<(i32, SignalFn)> for ProcessSignaled {
    type Error = io::Error;

    fn try_from((pid, send): (i32, SignalFn)) -> io::Result<Self> {
        let Ok(raw_pid) = u32::try_from(pid) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to signal non-process pid",
            ));
        };
        match send(raw_pid) {
            Ok(_) => Ok(Self(())),
            Err(ProcessSignalError::InvalidPid(_)) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to signal non-process pid",
            )),
            Err(
                ProcessSignalError::PermissionDenied { source, .. }
                | ProcessSignalError::Failed { source, .. },
            ) => Err(source),
            Err(ProcessSignalError::Unsupported { .. }) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "process signaling is not supported on this platform",
            )),
        }
    }
}

#[cfg(not(target_os = "windows"))]
impl TryFrom<i32> for ProcessTerminated {
    type Error = io::Error;

    fn try_from(pid: i32) -> io::Result<Self> {
        let _ = ProcessSignaled::try_from((pid, ProcessSignal::terminate as SignalFn))?;
        Ok(Self(()))
    }
}

#[cfg(not(target_os = "windows"))]
impl TryFrom<i32> for ProcessKilled {
    type Error = io::Error;

    fn try_from(pid: i32) -> io::Result<Self> {
        let _ = ProcessSignaled::try_from((pid, ProcessSignal::kill as SignalFn))?;
        Ok(Self(()))
    }
}

pub(crate) struct StdinIsTty(pub(crate) bool);

pub(crate) struct EnteredRawStdin(pub(crate) RawStdinGuard);

pub(crate) struct RawStdinRead<'a>(
    pub(crate) Pin<Box<dyn Future<Output = Option<Vec<u8>>> + Send + 'a>>,
);

pub(crate) struct DefaultManagedAgent(pub(crate) ManagedAgent);

#[cfg(test)]
pub(crate) struct UnmanagedAgent(pub(crate) ManagedAgent);

pub(crate) struct ManagedAgentBootedOut(pub(crate) bool);

pub(crate) struct DetachedSpawnPrepared(pub(crate) ());

pub(crate) struct ServiceRegistered(pub(crate) ());

pub(crate) struct LegacyAgentBootedOut(pub(crate) ());

pub(crate) struct ServiceLogsExecuted(pub(crate) i32);

pub(crate) struct CliBeforeStop(pub(crate) ());

pub(crate) struct CliStartService(pub(crate) i32);

pub(crate) struct CliInstallService(pub(crate) i32);

pub(crate) struct CliUninstallService(pub(crate) i32);

pub(crate) struct CliRemotePair(pub(crate) i32);

pub(crate) struct CliRemoteList(pub(crate) i32);

pub(crate) struct CliRemoteRevoke(pub(crate) i32);

#[cfg(test)]
pub(crate) struct TestProcessIdentity(pub(crate) Option<String>);

#[cfg(test)]
pub(crate) struct TestProcessAlive(pub(crate) bool);

#[cfg(test)]
pub(crate) struct TestProcessStateLabel(pub(crate) String);
