#[cfg(target_os = "windows")]
use std::fs::{File, OpenOptions};
#[cfg(target_os = "windows")]
use std::io;
#[cfg(target_os = "windows")]
use std::path::Path;
#[cfg(target_os = "windows")]
use std::time::Duration;

#[cfg(target_os = "windows")]
use vmux_job::process::Reaper;
#[cfg(target_os = "windows")]
use vmux_profile::{ServicePaths, SessionEnvironment};

#[cfg(target_os = "windows")]
use super::{
    CliBeforeStop, CliInstallService, CliRemoteList, CliRemotePair, CliRemoteRevoke,
    CliStartService, CliUninstallService, ConnectedLocalStream, DefaultManagedAgent,
    DetachedServiceChild, DetachedSpawnPrepared, EffectiveUid, EnteredRawStdin,
    LegacyAgentBootedOut, LocalReadTimeout, LocalWriteTimeout, LockedAuthorizationFile,
    ManagedAgentBootedOut, NonblockingLockFlags, ProcessAlive, ProcessKilled, ProcessTerminated,
    RawStdinRead, ServiceLogsExecuted, ServiceRegistered, SocketProbe, StdinIsTty,
};
#[cfg(all(target_os = "windows", test))]
use super::{TestProcessAlive, TestProcessIdentity, TestProcessStateLabel, UnmanagedAgent};
#[cfg(target_os = "windows")]
use crate::DaemonBinary;
#[cfg(target_os = "windows")]
use crate::registry::{Backend, RegistrationError, RegistrationStep};
#[cfg(target_os = "windows")]
pub(crate) use win32::{AuthFileLock, RawStdinGuard};
#[cfg(target_os = "windows")]
use win32::{Win32Console, Win32FileLock, Win32NamedPipe, Win32Process, WindowsStartupAgent};

mod pipe_codec;
mod startup_spec;
#[cfg(target_os = "windows")]
mod win32;

#[cfg(target_os = "windows")]
pub(crate) const SUPPORTS_SERVICE_CONTROL: bool = true;

#[cfg(target_os = "windows")]
pub(crate) type LocalStream = File;

#[cfg(target_os = "windows")]
pub(crate) struct ManagedAgent(Option<WindowsStartupAgent>);

#[cfg(target_os = "windows")]
impl TryFrom<&Path> for SocketProbe {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        Win32NamedPipe::is_socket(path).map(Self)
    }
}

#[cfg(target_os = "windows")]
impl From<&mut OpenOptions> for NonblockingLockFlags {
    fn from(options: &mut OpenOptions) -> Self {
        Win32FileLock::apply_flags(options);
        Self(())
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<&Path> for ConnectedLocalStream {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        Win32NamedPipe::from_path(path)?.connect().map(Self)
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<(&Path, Duration)> for ConnectedLocalStream {
    type Error = io::Error;

    fn try_from((path, timeout): (&Path, Duration)) -> io::Result<Self> {
        Win32NamedPipe::from_path(path)?
            .connect_timeout(timeout)
            .map(Self)
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<(&LocalStream, Option<Duration>)> for LocalReadTimeout {
    type Error = io::Error;

    fn try_from((_stream, _timeout): (&LocalStream, Option<Duration>)) -> io::Result<Self> {
        Ok(Self(()))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<(&LocalStream, Option<Duration>)> for LocalWriteTimeout {
    type Error = io::Error;

    fn try_from((_stream, _timeout): (&LocalStream, Option<Duration>)) -> io::Result<Self> {
        Ok(Self(()))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<&Path> for LockedAuthorizationFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        Win32FileLock::new(path).acquire().map(Self)
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<&Path> for DetachedServiceChild {
    type Error = io::Error;

    fn try_from(binary: &Path) -> io::Result<Self> {
        Win32Process::spawn_detached(binary).map(Self)
    }
}

#[cfg(target_os = "windows")]
impl From<()> for EffectiveUid {
    fn from((): ()) -> Self {
        Self(0)
    }
}

#[cfg(target_os = "windows")]
impl From<i32> for ProcessAlive {
    fn from(pid: i32) -> Self {
        Self(Win32Process(pid).is_alive())
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<i32> for ProcessTerminated {
    type Error = io::Error;

    fn try_from(pid: i32) -> io::Result<Self> {
        Win32Process(pid).terminate()?;
        Ok(Self(()))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<i32> for ProcessKilled {
    type Error = io::Error;

    fn try_from(pid: i32) -> io::Result<Self> {
        Win32Process(pid).terminate()?;
        Ok(Self(()))
    }
}

#[cfg(target_os = "windows")]
impl From<()> for StdinIsTty {
    fn from((): ()) -> Self {
        Self(Win32Console::is_tty())
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<()> for EnteredRawStdin {
    type Error = String;

    fn try_from((): ()) -> Result<Self, String> {
        Win32Console::enter_raw().map(Self)
    }
}

#[cfg(target_os = "windows")]
impl<'a> From<&'a RawStdinGuard> for RawStdinRead<'a> {
    fn from(guard: &'a RawStdinGuard) -> Self {
        Self(Box::pin(Win32Console::read_raw(guard)))
    }
}

#[cfg(target_os = "windows")]
impl From<()> for DefaultManagedAgent {
    fn from((): ()) -> Self {
        if ServicePaths::build_profile() == "release"
            && !SessionEnvironment::requires_inherited_service_environment()
        {
            Self(ManagedAgent(Some(WindowsStartupAgent::for_profile(
                "release",
            ))))
        } else {
            Self(ManagedAgent(None))
        }
    }
}

#[cfg(all(target_os = "windows", test))]
impl From<()> for UnmanagedAgent {
    fn from((): ()) -> Self {
        Self(ManagedAgent(None))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<&ManagedAgent> for ManagedAgentBootedOut {
    type Error = io::Error;

    fn try_from(agent: &ManagedAgent) -> io::Result<Self> {
        Ok(Self(agent.0.is_some()))
    }
}

#[cfg(target_os = "windows")]
impl From<&DaemonBinary> for DetachedSpawnPrepared {
    fn from(_binary: &DaemonBinary) -> Self {
        Self(())
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<(&Backend, &DaemonBinary)> for ServiceRegistered {
    type Error = RegistrationError;

    fn try_from((backend, binary): (&Backend, &DaemonBinary)) -> Result<Self, RegistrationError> {
        for step in backend.registration_steps() {
            if matches!(step, RegistrationStep::EnsureLaunchAgent) {
                WindowsStartupAgent::for_profile(ServicePaths::build_profile())
                    .ensure_running(&binary.0)
                    .map_err(RegistrationError::from)?;
            }
        }
        Ok(Self(()))
    }
}

#[cfg(target_os = "windows")]
impl From<&str> for LegacyAgentBootedOut {
    fn from(_label: &str) -> Self {
        Self(())
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<(&Path, bool)> for ServiceLogsExecuted {
    type Error = io::Error;

    fn try_from((log_path, follow): (&Path, bool)) -> io::Result<Self> {
        WindowsStartupAgent::exec_logs(log_path, follow).map(Self)
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<()> for CliBeforeStop {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        Ok(Self(()))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<(fn() -> bool, fn() -> io::Result<()>)> for CliStartService {
    type Error = io::Error;

    fn try_from((is_live, wait_live): (fn() -> bool, fn() -> io::Result<()>)) -> io::Result<Self> {
        if is_live() {
            return Ok(Self(0));
        }
        let binary = DaemonBinary::current()?;
        let detached = ServicePaths::build_profile() != "release"
            || SessionEnvironment::requires_inherited_service_environment();
        if detached {
            Reaper::start(DetachedServiceChild::try_from(binary.0.as_path())?.0)?;
        } else {
            WindowsStartupAgent::current().ensure_running(&binary.0)?;
        }
        wait_live()?;
        Ok(Self(0))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<()> for CliInstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let binary = DaemonBinary::current()?;
        let target = WindowsStartupAgent::current().install(&binary.0)?;
        println!("installed: {}", target.display());
        Ok(Self(0))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<()> for CliUninstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let target = WindowsStartupAgent::current().uninstall()?;
        println!("uninstalled: {}", target.display());
        Ok(Self(0))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<bool> for CliRemotePair {
    type Error = io::Error;

    fn try_from(_reset: bool) -> io::Result<Self> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(Self(2))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<()> for CliRemoteList {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(Self(2))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<&str> for CliRemoteRevoke {
    type Error = io::Error;

    fn try_from(_client_id: &str) -> io::Result<Self> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(Self(2))
    }
}

#[cfg(all(target_os = "windows", test))]
impl From<u32> for TestProcessIdentity {
    fn from(_pid: u32) -> Self {
        Self(None)
    }
}

#[cfg(all(target_os = "windows", test))]
impl From<(u32, &Option<String>)> for TestProcessAlive {
    fn from((pid, _identity): (u32, &Option<String>)) -> Self {
        Self(Win32Process(pid as i32).is_alive())
    }
}

#[cfg(all(target_os = "windows", test))]
impl From<u32> for TestProcessStateLabel {
    fn from(pid: u32) -> Self {
        if Win32Process(pid as i32).is_alive() {
            Self("alive".to_string())
        } else {
            Self("gone".to_string())
        }
    }
}
