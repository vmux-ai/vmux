use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

use vmux_job::process::Reaper;
#[cfg(test)]
use vmux_process::ProcessSignal;
use vmux_profile::{ServicePaths, SessionEnvironment};
use vmux_transport::DeviceId;

use super::sm_app_service::AppService;
use super::{
    CliBeforeStop, CliInstallService, CliRemoteList, CliRemotePair, CliRemoteRevoke,
    CliStartService, CliUninstallService, DefaultManagedAgent, DetachedServiceChild,
    DetachedSpawnPrepared, LegacyAgentBootedOut, ManagedAgentBootedOut, ServiceRegistered,
};
#[cfg(test)]
use super::{TestProcessAlive, TestProcessIdentity, TestProcessStateLabel, UnmanagedAgent};
use crate::bundle::{AppBundle, EMBEDDED_AGENT_PLIST};
use crate::cleanup::LegacyRegistrations;
use crate::pairing::PreparedPairing;
use crate::registry::{Backend, RegistrationError, RegistrationStep};
use crate::storage::pairing::RelayStorage;
use crate::storage::service::ServiceFs;
use crate::{
    DaemonBinary, LaunchAgent, RemoteAuthorizationStore, RemoteAuthorizationStoreIo,
    RemoteExposureIo, RemotePaths,
};

pub(crate) const SUPPORTS_SERVICE_CONTROL: bool = true;

pub(crate) struct ManagedAgent(Option<LaunchAgent>);

#[derive(Clone, Copy)]
struct LaunchctlArgs<'a>(&'a [&'a OsStr]);

impl LaunchctlArgs<'_> {
    fn run(self) -> io::Result<ExitStatus> {
        Command::new("launchctl").args(self.0).status()
    }
}

#[derive(Clone, Copy)]
struct LaunchdPlist<'a>(&'a Path);

impl LaunchdPlist<'_> {
    fn bootstrap(self) -> io::Result<()> {
        let domain = format!("gui/{}", unsafe { libc::getuid() });
        let status = LaunchctlArgs(&[
            OsStr::new("bootstrap"),
            OsStr::new(&domain),
            self.0.as_os_str(),
        ])
        .run()?;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl bootstrap exited nonzero");
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LaunchdAgent<'a>(pub(crate) &'a LaunchAgent);

impl LaunchdAgent<'_> {
    pub(crate) fn install(self, binary_path: &Path) -> io::Result<PathBuf> {
        let plist = self.0.plist_path()?;
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let log = ServicePaths::current().log();
        self.reconcile_plist(&plist, binary_path, &log)?;
        LaunchdPlist(&plist).bootstrap()?;
        Ok(plist)
    }

    pub(crate) fn uninstall(self) -> io::Result<()> {
        let plist = self.0.plist_path()?;
        if plist.exists() {
            let _ = self.bootout();
            ServiceFs(&plist).remove_file()?;
        }
        Ok(())
    }

    pub(crate) fn bootout(self) -> io::Result<()> {
        let target = format!("gui/{}/{}", unsafe { libc::getuid() }, self.0.label());
        let status = LaunchctlArgs(&[OsStr::new("bootout"), OsStr::new(&target)]).run()?;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl bootout exited nonzero");
        }
        Ok(())
    }

    pub(crate) fn ensure_running(self, binary_path: &Path) -> io::Result<()> {
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let plist = self.0.plist_path()?;
        let log = ServicePaths::current().log();
        let rewrote = self.reconcile_plist(&plist, binary_path, &log)?;
        if rewrote {
            let _ = self.bootout();
        }
        LaunchdPlist(&plist).bootstrap()?;
        self.kickstart()
    }

    pub(crate) fn kickstart(self) -> io::Result<()> {
        let target = format!("gui/{}/{}", unsafe { libc::getuid() }, self.0.label());
        let status = LaunchctlArgs(&[
            OsStr::new("kickstart"),
            OsStr::new("-k"),
            OsStr::new(&target),
        ])
        .run()?;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl kickstart exited nonzero");
        }
        Ok(())
    }

    pub(crate) fn reconcile_plist(
        self,
        plist: &Path,
        binary_path: &Path,
        log_path: &Path,
    ) -> io::Result<bool> {
        let desired = self.0.plist_xml(binary_path, log_path);
        let current = match ServiceFs(plist).read_to_string() {
            Ok(s) => Some(s),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if current.as_deref() == Some(desired.as_str()) {
            return Ok(false);
        }
        if let Some(parent) = plist.parent() {
            fs::create_dir_all(parent)?;
        }
        ServiceFs(plist).write(desired)?;
        Ok(true)
    }
}

impl From<()> for DefaultManagedAgent {
    fn from((): ()) -> Self {
        if ServicePaths::build_profile() == "release"
            && !SessionEnvironment::requires_inherited_service_environment()
        {
            Self(ManagedAgent(Some(LaunchAgent::for_profile("release"))))
        } else {
            Self(ManagedAgent(None))
        }
    }
}

#[cfg(test)]
impl From<()> for UnmanagedAgent {
    fn from((): ()) -> Self {
        Self(ManagedAgent(None))
    }
}

impl TryFrom<&ManagedAgent> for ManagedAgentBootedOut {
    type Error = io::Error;

    fn try_from(agent: &ManagedAgent) -> io::Result<Self> {
        let Some(agent) = &agent.0 else {
            return Ok(Self(false));
        };
        LaunchdAgent(agent).bootout()?;
        Ok(Self(true))
    }
}

impl From<&DaemonBinary> for DetachedSpawnPrepared {
    fn from(binary: &DaemonBinary) -> Self {
        if !SessionEnvironment::requires_inherited_service_environment()
            && AppBundle::try_from(binary.0.as_path()).is_ok()
            && let Err(error) = AppService::agent(EMBEDDED_AGENT_PLIST).unregister()
        {
            tracing::debug!(%error, "unregister embedded agent before detached spawn");
        }
        Self(())
    }
}

impl TryFrom<(&Backend, &DaemonBinary)> for ServiceRegistered {
    type Error = RegistrationError;

    fn try_from((backend, binary): (&Backend, &DaemonBinary)) -> Result<Self, RegistrationError> {
        for step in backend.registration_steps() {
            let step_result = match step {
                RegistrationStep::CleanupLegacy => {
                    match LegacyRegistrations::current().and_then(LegacyRegistrations::cleanup) {
                        Ok(0) => {}
                        Ok(n) => tracing::info!(removed = n, "removed legacy launchd plists"),
                        Err(e) => {
                            tracing::warn!(%e, "legacy plist cleanup failed (continuing)")
                        }
                    }
                    Ok(())
                }
                RegistrationStep::UnregisterMainApp => {
                    if let Err(e) = AppService::main_app().unregister() {
                        tracing::debug!(%e, "unregister main app login item (ignored)");
                    }
                    Ok(())
                }
                RegistrationStep::UnregisterEmbeddedAgent => {
                    let agent = AppService::agent(EMBEDDED_AGENT_PLIST);
                    if let Err(e) = agent.unregister() {
                        tracing::debug!(%e, "unregister embedded agent (ignored)");
                    }
                    Ok(())
                }
                RegistrationStep::RegisterEmbeddedAgent => AppService::agent(EMBEDDED_AGENT_PLIST)
                    .register()
                    .map_err(RegistrationError::from),
                RegistrationStep::KickstartEmbeddedAgent => {
                    LaunchdAgent(&LaunchAgent::for_profile("release"))
                        .kickstart()
                        .map_err(RegistrationError::from)
                }
                RegistrationStep::EnsureLaunchAgent => {
                    LaunchdAgent(&LaunchAgent::for_profile(ServicePaths::build_profile()))
                        .ensure_running(&binary.0)
                        .map_err(RegistrationError::from)
                }
            };
            step_result?;
        }
        Ok(Self(()))
    }
}

impl From<&str> for LegacyAgentBootedOut {
    fn from(label: &str) -> Self {
        let target = format!("gui/{}/{label}", unsafe { libc::getuid() });
        let _ = LaunchctlArgs(&[OsStr::new("bootout"), OsStr::new(&target)]).run();
        Self(())
    }
}

impl TryFrom<()> for CliBeforeStop {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let detached = ServicePaths::build_profile() != "release"
            || SessionEnvironment::requires_inherited_service_environment();
        if !detached {
            LaunchdAgent(&LaunchAgent::current()).bootout()?;
        }
        Ok(Self(()))
    }
}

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
            LaunchdAgent(&LaunchAgent::current()).ensure_running(&binary.0)?;
        }
        wait_live()?;
        Ok(Self(0))
    }
}

impl TryFrom<()> for CliInstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let binary = DaemonBinary::current()?;
        let plist = LaunchdAgent(&LaunchAgent::current()).install(&binary.0)?;
        println!("installed: {}", plist.display());
        Ok(Self(0))
    }
}

impl TryFrom<()> for CliUninstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let agent = LaunchAgent::current();
        LaunchdAgent(&agent).uninstall()?;
        let plist = agent.plist_path()?;
        println!("uninstalled: {}", plist.display());
        Ok(Self(0))
    }
}

impl TryFrom<bool> for CliRemotePair {
    type Error = io::Error;

    fn try_from(reset: bool) -> io::Result<Self> {
        let agent = LaunchAgent::current();
        if reset {
            let remote = RemotePaths::current();
            let _ = LaunchdAgent(&agent).bootout();
            let _ = fs::remove_file(remote.relay_token());
            let _ = RemoteAuthorizationStoreIo(&RemoteAuthorizationStore::current()).reset();
            let _ = fs::remove_file(remote.relay_device());
            let _ = fs::remove_file(remote.relay_url());
            let _ = fs::remove_file(remote.relay_registration());
        }
        let prepared =
            PreparedPairing::prepare(&RemoteAuthorizationStore::current(), Duration::from_secs(5))?;
        LaunchdAgent(&agent).ensure_running(&DaemonBinary::current()?.0)?;
        RemoteExposureIo::set_enabled(true)?;
        let relay_storage = RelayStorage(prepared.relay);
        let deadline = Instant::now() + Duration::from_secs(20);
        let pairing_url = loop {
            if let Some(pairing) = relay_storage
                .pairing("", &prepared.pairing_token)
                .map_err(io::Error::other)?
            {
                break pairing.url;
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "{} has not registered this desktop yet",
                        relay_storage.0.url()
                    ),
                ));
            }
            thread::sleep(Duration::from_millis(100));
        };
        println!("paste into Vmux Remote: {pairing_url}");
        Ok(Self(0))
    }
}

impl TryFrom<()> for CliRemoteList {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let devices = RemoteAuthorizationStoreIo(&RemoteAuthorizationStore::current()).devices()?;
        for device in devices {
            println!("{}\t{}", device.id.as_str(), device.authorized_at_unix);
        }
        Ok(Self(0))
    }
}

impl TryFrom<&str> for CliRemoteRevoke {
    type Error = io::Error;

    fn try_from(client_id: &str) -> io::Result<Self> {
        let client_id = DeviceId::new(client_id);
        let revoked =
            RemoteAuthorizationStoreIo(&RemoteAuthorizationStore::current()).revoke(&client_id)?;
        if revoked {
            println!("revoked {}", client_id.as_str());
            Ok(Self(0))
        } else {
            eprintln!("device not found: {}", client_id.as_str());
            Ok(Self(1))
        }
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
    fn from((pid, _identity): (u32, &Option<String>)) -> Self {
        Self(ProcessSignal::is_alive(pid))
    }
}

#[cfg(test)]
impl From<u32> for TestProcessStateLabel {
    fn from(_pid: u32) -> Self {
        Self("n/a".to_string())
    }
}

#[cfg(test)]
mod tests {
    use vmux_test::TestTempDir;

    use super::*;

    #[test]
    fn reconcile_plist_at_writes_when_missing() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = TestTempDir::new("vmux-svc-macos-missing").unwrap();
        let plist = directory.join("service.plist");
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");

        let rewrote = LaunchdAgent(&agent)
            .reconcile_plist(&plist, &bin, &log)
            .expect("reconcile");

        assert!(rewrote, "expected reconcile to report write");
        let on_disk = std::fs::read_to_string(&plist).expect("plist exists");
        assert_eq!(on_disk, agent.plist_xml(&bin, &log));
    }

    #[test]
    fn reconcile_plist_at_rewrites_when_binary_path_drifts() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = TestTempDir::new("vmux-svc-macos-bin").unwrap();
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let old_bin = PathBuf::from("/old/worktree/target/debug/vmux_service");
        let new_bin = PathBuf::from("/new/worktree/target/debug/vmux_service");
        let plist = directory
            .write_file("service.plist", agent.plist_xml(&old_bin, &log))
            .expect("seed plist");

        let rewrote = LaunchdAgent(&agent)
            .reconcile_plist(&plist, &new_bin, &log)
            .expect("reconcile");

        assert!(rewrote, "expected reconcile to rewrite drifted plist");
        let on_disk = std::fs::read_to_string(&plist).expect("plist exists");
        assert!(
            on_disk.contains("/new/worktree/target/debug/vmux_service"),
            "expected new binary path in {on_disk}"
        );
        assert!(
            !on_disk.contains("/old/worktree/target/debug/vmux_service"),
            "expected old binary path gone from {on_disk}"
        );
    }

    #[test]
    fn reconcile_plist_at_rewrites_when_env_var_key_drifts() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = TestTempDir::new("vmux-svc-macos-env").unwrap();
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let legacy_xml = agent
            .plist_xml(&bin, &log)
            .replace("VMUX_BUILD_PROFILE", "VMUX_PROFILE");
        let plist = directory
            .write_file("service.plist", &legacy_xml)
            .expect("seed legacy plist");

        let rewrote = LaunchdAgent(&agent)
            .reconcile_plist(&plist, &bin, &log)
            .expect("reconcile");

        assert!(
            rewrote,
            "expected reconcile to rewrite legacy env-var plist"
        );
        let on_disk = std::fs::read_to_string(&plist).expect("plist exists");
        assert!(
            on_disk.contains("<key>VMUX_BUILD_PROFILE</key>"),
            "expected new env var key in {on_disk}"
        );
        assert!(
            !on_disk.contains("<key>VMUX_PROFILE</key>"),
            "expected legacy env var key gone from {on_disk}"
        );
    }

    #[test]
    fn reconcile_plist_at_no_op_when_matching() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = TestTempDir::new("vmux-svc-macos-noop").unwrap();
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let xml = agent.plist_xml(&bin, &log);
        let plist = directory
            .write_file("service.plist", &xml)
            .expect("seed matching plist");
        let mtime_before = std::fs::metadata(&plist)
            .expect("metadata")
            .modified()
            .expect("mtime");

        std::thread::sleep(std::time::Duration::from_millis(10));
        let rewrote = LaunchdAgent(&agent)
            .reconcile_plist(&plist, &bin, &log)
            .expect("reconcile");

        assert!(!rewrote, "expected reconcile to skip matching plist");
        let mtime_after = std::fs::metadata(&plist)
            .expect("metadata")
            .modified()
            .expect("mtime");
        assert_eq!(
            mtime_before, mtime_after,
            "plist should not have been touched"
        );
    }
}
