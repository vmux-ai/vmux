#[cfg(target_os = "linux")]
use std::io;

#[cfg(target_os = "linux")]
use vmux_job::process::Reaper;
#[cfg(all(target_os = "linux", test))]
use vmux_process::ProcessSignal;
#[cfg(target_os = "linux")]
use vmux_profile::{ServicePaths, SessionEnvironment};

#[cfg(target_os = "linux")]
use super::{
    CliBeforeStop, CliInstallService, CliRemoteList, CliRemotePair, CliRemoteRevoke,
    CliStartService, CliUninstallService, DefaultManagedAgent, DetachedServiceChild,
    DetachedSpawnPrepared, LegacyAgentBootedOut, ManagedAgentBootedOut, ServiceRegistered,
};
#[cfg(all(target_os = "linux", test))]
use super::{TestProcessAlive, TestProcessIdentity, TestProcessStateLabel, UnmanagedAgent};
#[cfg(target_os = "linux")]
use crate::DaemonBinary;
#[cfg(target_os = "linux")]
use crate::registry::{Backend, RegistrationError, RegistrationStep};
#[cfg(target_os = "linux")]
use systemd_ctl::SystemdAgent;

#[cfg(target_os = "linux")]
mod systemd_ctl;
mod systemd_unit;

#[cfg(target_os = "linux")]
pub(crate) const SUPPORTS_SERVICE_CONTROL: bool = true;

#[cfg(target_os = "linux")]
pub(crate) struct ManagedAgent(Option<SystemdAgent>);

#[cfg(target_os = "linux")]
impl From<()> for DefaultManagedAgent {
    fn from((): ()) -> Self {
        if ServicePaths::build_profile() == "release"
            && !SessionEnvironment::requires_inherited_service_environment()
        {
            Self(ManagedAgent(Some(SystemdAgent::for_profile("release"))))
        } else {
            Self(ManagedAgent(None))
        }
    }
}

#[cfg(all(target_os = "linux", test))]
impl From<()> for UnmanagedAgent {
    fn from((): ()) -> Self {
        Self(ManagedAgent(None))
    }
}

#[cfg(target_os = "linux")]
impl TryFrom<&ManagedAgent> for ManagedAgentBootedOut {
    type Error = io::Error;

    fn try_from(agent: &ManagedAgent) -> io::Result<Self> {
        let Some(agent) = &agent.0 else {
            return Ok(Self(false));
        };
        agent.stop()?;
        Ok(Self(true))
    }
}

#[cfg(target_os = "linux")]
impl From<&DaemonBinary> for DetachedSpawnPrepared {
    fn from(_binary: &DaemonBinary) -> Self {
        Self(())
    }
}

#[cfg(target_os = "linux")]
impl TryFrom<(&Backend, &DaemonBinary)> for ServiceRegistered {
    type Error = RegistrationError;

    fn try_from((backend, binary): (&Backend, &DaemonBinary)) -> Result<Self, RegistrationError> {
        for step in backend.registration_steps() {
            if matches!(step, RegistrationStep::EnsureLaunchAgent) {
                SystemdAgent::for_profile(ServicePaths::build_profile())
                    .ensure_running(&binary.0)
                    .map_err(RegistrationError::from)?;
            }
        }
        Ok(Self(()))
    }
}

#[cfg(target_os = "linux")]
impl From<&str> for LegacyAgentBootedOut {
    fn from(_label: &str) -> Self {
        Self(())
    }
}

#[cfg(target_os = "linux")]
impl TryFrom<()> for CliBeforeStop {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let detached = ServicePaths::build_profile() != "release"
            || SessionEnvironment::requires_inherited_service_environment();
        if !detached {
            SystemdAgent::current().stop()?;
        }
        Ok(Self(()))
    }
}

#[cfg(target_os = "linux")]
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
            SystemdAgent::current().ensure_running(&binary.0)?;
        }
        wait_live()?;
        Ok(Self(0))
    }
}

#[cfg(target_os = "linux")]
impl TryFrom<()> for CliInstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let binary = DaemonBinary::current()?;
        let path = SystemdAgent::current().install(&binary.0)?;
        println!("installed: {}", path.display());
        Ok(Self(0))
    }
}

#[cfg(target_os = "linux")]
impl TryFrom<()> for CliUninstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let path = SystemdAgent::current().uninstall()?;
        println!("uninstalled: {}", path.display());
        Ok(Self(0))
    }
}

#[cfg(target_os = "linux")]
impl TryFrom<bool> for CliRemotePair {
    type Error = io::Error;

    fn try_from(_reset: bool) -> io::Result<Self> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(Self(2))
    }
}

#[cfg(target_os = "linux")]
impl TryFrom<()> for CliRemoteList {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(Self(2))
    }
}

#[cfg(target_os = "linux")]
impl TryFrom<&str> for CliRemoteRevoke {
    type Error = io::Error;

    fn try_from(_client_id: &str) -> io::Result<Self> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(Self(2))
    }
}

#[cfg(all(target_os = "linux", test))]
impl From<u32> for TestProcessIdentity {
    fn from(pid: u32) -> Self {
        Self(test_proc::ProcStat(pid).starttime())
    }
}

#[cfg(all(target_os = "linux", test))]
impl From<(u32, &Option<String>)> for TestProcessAlive {
    fn from((pid, identity): (u32, &Option<String>)) -> Self {
        if !ProcessSignal::is_alive(pid) {
            return Self(false);
        }
        let stat = test_proc::ProcStat(pid);
        Self(stat.state() != Some('Z') && stat.starttime() == *identity)
    }
}

#[cfg(all(target_os = "linux", test))]
impl From<u32> for TestProcessStateLabel {
    fn from(pid: u32) -> Self {
        Self(
            test_proc::ProcStat(pid)
                .state()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "gone".to_string()),
        )
    }
}

#[cfg(test)]
#[cfg(target_os = "linux")]
mod test_proc {
    use vmux_path::BoundedFile;

    pub(super) struct ProcStat(pub(super) u32);

    impl ProcStat {
        pub(super) fn state(&self) -> Option<char> {
            let stat =
                BoundedFile::read_regular_to_string(format!("/proc/{}/stat", self.0), 16 * 1024)
                    .ok()?;
            stat.rsplit_once(')')?.1.trim_start().chars().next()
        }

        pub(super) fn starttime(&self) -> Option<String> {
            let stat =
                BoundedFile::read_regular_to_string(format!("/proc/{}/stat", self.0), 16 * 1024)
                    .ok()?;
            stat.rsplit_once(')')?
                .1
                .split_whitespace()
                .nth(19)
                .map(str::to_string)
        }
    }
}
