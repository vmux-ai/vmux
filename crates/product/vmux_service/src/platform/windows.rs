#[cfg(target_os = "windows")]
use std::fs::File;
#[cfg(target_os = "windows")]
use std::io;
#[cfg(target_os = "windows")]
use std::path::{Path, PathBuf};
#[cfg(target_os = "windows")]
use std::time::Duration;

#[cfg(target_os = "windows")]
use vmux_job::process::Reaper;
#[cfg(target_os = "windows")]
use vmux_profile::{ServicePaths, SessionEnvironment};

#[cfg(target_os = "windows")]
use super::{
    CliBeforeStop, CliInstallService, CliRemoteList, CliRemotePair, CliRemoteRevoke,
    CliStartService, CliUninstallService, DefaultManagedAgent, DetachedServiceChild,
    DetachedSpawnPrepared, EffectiveUid, LegacyAgentBootedOut, LocalReadTimeout, LocalWriteTimeout,
    ManagedAgentBootedOut, ProcessAlive, ProcessKilled, ProcessTerminated, ServiceRegistered,
};
#[cfg(all(target_os = "windows", test))]
use super::{TestProcessAlive, TestProcessIdentity, TestProcessStateLabel, UnmanagedAgent};
#[cfg(target_os = "windows")]
use crate::DaemonBinary;
#[cfg(target_os = "windows")]
use crate::registry::{Backend, RegistrationError, RegistrationStep};
#[cfg(target_os = "windows")]
use startup_spec::{WindowsRunKeyEntry, WindowsStartupSpec};
#[cfg(target_os = "windows")]
pub(crate) use win32::{AuthFileLock, RawStdinGuard};
#[cfg(target_os = "windows")]
use win32::{Win32Process, WindowsStartupAgent};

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
impl From<()> for EffectiveUid {
    fn from((): ()) -> Self {
        Self(0)
    }
}

#[cfg(target_os = "windows")]
impl From<i32> for ProcessAlive {
    fn from(pid: i32) -> Self {
        Self(bool::from(Win32Process(pid)))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<i32> for ProcessTerminated {
    type Error = io::Error;

    fn try_from(pid: i32) -> io::Result<Self> {
        <()>::try_from(Win32Process(pid))?;
        Ok(Self(()))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<i32> for ProcessKilled {
    type Error = io::Error;

    fn try_from(pid: i32) -> io::Result<Self> {
        <()>::try_from(Win32Process(pid))?;
        Ok(Self(()))
    }
}

#[cfg(target_os = "windows")]
impl From<()> for DefaultManagedAgent {
    fn from((): ()) -> Self {
        if ServicePaths::build_profile() == "release"
            && !SessionEnvironment::requires_inherited_service_environment()
        {
            Self(ManagedAgent(Some(WindowsStartupAgent {
                profile: "release".to_string(),
            })))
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
        Ok(Self(
            agent
                .0
                .as_ref()
                .is_some_and(|entry| !entry.profile.is_empty()),
        ))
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
                let spec = WindowsStartupSpec::from((
                    ServicePaths::build_profile(),
                    binary.0.as_path(),
                    Path::is_file,
                ));
                let _ = PathBuf::try_from(spec).map_err(RegistrationError::from)?;
                Reaper::start(
                    DetachedServiceChild::try_from(binary.0.as_path())
                        .map_err(RegistrationError::from)?
                        .0,
                )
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
        if !detached {
            let spec = WindowsStartupSpec::from((
                ServicePaths::build_profile(),
                binary.0.as_path(),
                Path::is_file,
            ));
            let _ = PathBuf::try_from(spec)?;
        }
        Reaper::start(DetachedServiceChild::try_from(binary.0.as_path())?.0)?;
        wait_live()?;
        Ok(Self(0))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<()> for CliInstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let binary = DaemonBinary::current()?;
        let spec = WindowsStartupSpec::from((
            ServicePaths::build_profile(),
            binary.0.as_path(),
            Path::is_file,
        ));
        let target = PathBuf::try_from(spec)?;
        println!("installed: {}", target.display());
        Ok(Self(0))
    }
}

#[cfg(target_os = "windows")]
impl TryFrom<()> for CliUninstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let value_name =
            WindowsStartupSpec::from((ServicePaths::build_profile(), Path::new(""))).value_name;
        let entry = WindowsRunKeyEntry::try_from(value_name.as_str())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        let _ = <()>::try_from(&entry);
        let target = PathBuf::from(&entry);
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
        Self(bool::from(Win32Process(pid as i32)))
    }
}

#[cfg(all(target_os = "windows", test))]
impl From<u32> for TestProcessStateLabel {
    fn from(pid: u32) -> Self {
        if bool::from(Win32Process(pid as i32)) {
            Self("alive".to_string())
        } else {
            Self("gone".to_string())
        }
    }
}
