use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

use vmux_job::process::Reaper;
#[cfg(test)]
use vmux_process::Signal;
use vmux_profile::{Product, ServicePaths, SessionEnvironment};
use vmux_transport::DeviceId;

use super::sm_app_service::AppService;
use super::{
    CliBeforeStop, CliInstallService, CliRemoteList, CliRemotePair, CliRemoteRevoke,
    CliStartService, CliUninstallService, DefaultManagedAgent, DetachedServiceChild,
    DetachedSpawnPrepared, ManagedAgentBootedOut, ServiceRegistered,
};
#[cfg(test)]
use super::{TestProcessAlive, TestProcessIdentity, TestProcessStateLabel, UnmanagedAgent};
use crate::bundle::{AppBundle, EMBEDDED_AGENT_PLIST};
use crate::cleanup::LegacyRegistrations;
use crate::host::PlistXmlFn;
use crate::pairing::PreparedPairing;
use crate::registry::{Backend, RegistrationError, RegistrationStep};
use crate::storage::authorization::{AuthorizedDevice, RevokeDeviceFn};
use crate::storage::file::RemoteExposureUpdated;
use crate::storage::pairing::{RelayPairingFn, RelayStorage};
use crate::storage::service::{ServiceFs, ServiceWriteFn};
use crate::{
    DaemonBinary, LaunchAgent, RemoteAuthorizationStore, RemoteAuthorizationStoreIo, RemotePaths,
};

pub(crate) const SUPPORTS_SERVICE_CONTROL: bool = true;

pub(crate) struct ManagedAgent(Option<LaunchAgent>);

#[derive(Clone, Copy)]
struct LaunchctlArgs<'a>(&'a [&'a OsStr]);

struct LaunchctlStatus(ExitStatus);

impl TryFrom<LaunchctlArgs<'_>> for LaunchctlStatus {
    type Error = io::Error;

    fn try_from(args: LaunchctlArgs<'_>) -> io::Result<Self> {
        Command::new("launchctl").args(args.0).status().map(Self)
    }
}

#[derive(Clone, Copy)]
struct LaunchdPlist<'a>(&'a Path);

struct BootstrappedPlist;

impl TryFrom<LaunchdPlist<'_>> for BootstrappedPlist {
    type Error = io::Error;

    fn try_from(plist: LaunchdPlist<'_>) -> io::Result<Self> {
        let domain = format!("gui/{}", unsafe { libc::getuid() });
        let status = LaunchctlStatus::try_from(LaunchctlArgs(&[
            OsStr::new("bootstrap"),
            OsStr::new(&domain),
            plist.0.as_os_str(),
        ]))?
        .0;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl bootstrap exited nonzero");
        }
        Ok(Self)
    }
}

struct ReconciledPlist(bool);

impl TryFrom<(&LaunchAgent, &Path, &Path, &Path)> for ReconciledPlist {
    type Error = io::Error;

    fn try_from(
        (agent, plist, binary_path, log_path): (&LaunchAgent, &Path, &Path, &Path),
    ) -> io::Result<Self> {
        let desired = PlistXmlFn::from(agent)(binary_path, log_path);
        let current = match String::try_from(ServiceFs(plist)) {
            Ok(s) => Some(s),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if current.as_deref() == Some(desired.as_str()) {
            return Ok(Self(false));
        }
        if let Some(parent) = plist.parent() {
            fs::create_dir_all(parent)?;
        }
        ServiceWriteFn::from(ServiceFs(plist))(desired.as_bytes())?;
        Ok(Self(true))
    }
}

struct BootedOutAgent;

impl TryFrom<&LaunchAgent> for BootedOutAgent {
    type Error = io::Error;

    fn try_from(agent: &LaunchAgent) -> io::Result<Self> {
        let target = format!("gui/{}/{agent}", unsafe { libc::getuid() });
        let status = LaunchctlStatus::try_from(LaunchctlArgs(&[
            OsStr::new("bootout"),
            OsStr::new(&target),
        ]))?
        .0;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl bootout exited nonzero");
        }
        Ok(Self)
    }
}

struct KickstartedAgent;

impl TryFrom<&LaunchAgent> for KickstartedAgent {
    type Error = io::Error;

    fn try_from(agent: &LaunchAgent) -> io::Result<Self> {
        let target = format!("gui/{}/{agent}", unsafe { libc::getuid() });
        let status = LaunchctlStatus::try_from(LaunchctlArgs(&[
            OsStr::new("kickstart"),
            OsStr::new("-k"),
            OsStr::new(&target),
        ]))?
        .0;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl kickstart exited nonzero");
        }
        Ok(Self)
    }
}

struct InstalledAgent(PathBuf);

impl TryFrom<(&LaunchAgent, &Path)> for InstalledAgent {
    type Error = io::Error;

    fn try_from((agent, binary_path): (&LaunchAgent, &Path)) -> io::Result<Self> {
        let plist = PathBuf::try_from(agent)?;
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let log = ServicePaths::current().log();
        let _ = ReconciledPlist::try_from((agent, plist.as_path(), binary_path, log.as_path()))?;
        let _ = BootstrappedPlist::try_from(LaunchdPlist(&plist))?;
        Ok(Self(plist))
    }
}

struct UninstalledAgent;

impl TryFrom<&LaunchAgent> for UninstalledAgent {
    type Error = io::Error;

    fn try_from(agent: &LaunchAgent) -> io::Result<Self> {
        let plist = PathBuf::try_from(agent)?;
        if plist.exists() {
            let _ = BootedOutAgent::try_from(agent);
            <()>::try_from(ServiceFs(&plist))?;
        }
        Ok(Self)
    }
}

struct RunningAgent;

impl TryFrom<(&LaunchAgent, &Path)> for RunningAgent {
    type Error = io::Error;

    fn try_from((agent, binary_path): (&LaunchAgent, &Path)) -> io::Result<Self> {
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let plist = PathBuf::try_from(agent)?;
        let log = ServicePaths::current().log();
        let rewrote =
            ReconciledPlist::try_from((agent, plist.as_path(), binary_path, log.as_path()))?.0;
        if rewrote {
            let _ = BootedOutAgent::try_from(agent);
        }
        let _ = BootstrappedPlist::try_from(LaunchdPlist(&plist))?;
        let _ = KickstartedAgent::try_from(agent)?;
        Ok(Self)
    }
}

impl From<()> for DefaultManagedAgent {
    fn from((): ()) -> Self {
        if ServicePaths::build_profile() == "release"
            && !SessionEnvironment::requires_inherited_service_environment()
        {
            Self(ManagedAgent(Some(LaunchAgent::from("release"))))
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
        let _ = BootedOutAgent::try_from(agent)?;
        Ok(Self(true))
    }
}

impl From<&DaemonBinary> for DetachedSpawnPrepared {
    fn from(binary: &DaemonBinary) -> Self {
        if !SessionEnvironment::requires_inherited_service_environment()
            && AppBundle::try_from(binary.0.as_path()).is_ok()
            && let Err(error) = <()>::try_from(AppService::from(EMBEDDED_AGENT_PLIST))
        {
            tracing::debug!(%error, "unregister embedded agent before detached spawn");
        }
        Self(())
    }
}

impl TryFrom<(&Backend, &DaemonBinary)> for ServiceRegistered {
    type Error = RegistrationError;

    fn try_from((backend, binary): (&Backend, &DaemonBinary)) -> Result<Self, RegistrationError> {
        for step in backend.as_ref() {
            let step_result = match step {
                RegistrationStep::CleanupLegacy => {
                    match LegacyRegistrations::try_from(()).and_then(|registrations| {
                        let prefix = Product::service_id();
                        let dotted = format!("{prefix}.");
                        for path in registrations.as_ref() {
                            if let Some(name) = path.file_name().and_then(|name| name.to_str())
                                && let Some(stem) = name.strip_suffix(".plist")
                                && (stem == prefix || stem.starts_with(&dotted))
                            {
                                let target = format!("gui/{}/{stem}", unsafe { libc::getuid() });
                                let _ = LaunchctlStatus::try_from(LaunchctlArgs(&[
                                    OsStr::new("bootout"),
                                    OsStr::new(&target),
                                ]));
                            }
                        }
                        usize::try_from(registrations)
                    }) {
                        Ok(0) => {}
                        Ok(n) => tracing::info!(removed = n, "removed legacy launchd plists"),
                        Err(e) => {
                            tracing::warn!(%e, "legacy plist cleanup failed (continuing)")
                        }
                    }
                    Ok(())
                }
                RegistrationStep::UnregisterMainApp => {
                    if let Err(e) = <()>::try_from(AppService::default()) {
                        tracing::debug!(%e, "unregister main app login item (ignored)");
                    }
                    Ok(())
                }
                RegistrationStep::UnregisterEmbeddedAgent => {
                    if let Err(e) = <()>::try_from(AppService::from(EMBEDDED_AGENT_PLIST)) {
                        tracing::debug!(%e, "unregister embedded agent (ignored)");
                    }
                    Ok(())
                }
                RegistrationStep::RegisterEmbeddedAgent => {
                    <()>::try_from(&AppService::from(EMBEDDED_AGENT_PLIST))
                        .map_err(RegistrationError::from)
                }
                RegistrationStep::KickstartEmbeddedAgent => {
                    KickstartedAgent::try_from(&LaunchAgent::from("release"))
                        .map(|_| ())
                        .map_err(RegistrationError::from)
                }
                RegistrationStep::EnsureLaunchAgent => RunningAgent::try_from((
                    &LaunchAgent::from(ServicePaths::build_profile()),
                    binary.0.as_path(),
                ))
                .map(|_| ())
                .map_err(RegistrationError::from),
            };
            step_result?;
        }
        Ok(Self(()))
    }
}

impl TryFrom<()> for CliBeforeStop {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let detached = ServicePaths::build_profile() != "release"
            || SessionEnvironment::requires_inherited_service_environment();
        if !detached {
            let _ = BootedOutAgent::try_from(&LaunchAgent::default())?;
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
            let _ = RunningAgent::try_from((&LaunchAgent::default(), binary.0.as_path()))?;
        }
        wait_live()?;
        Ok(Self(0))
    }
}

impl TryFrom<()> for CliInstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let binary = DaemonBinary::current()?;
        let plist = InstalledAgent::try_from((&LaunchAgent::default(), binary.0.as_path()))?.0;
        println!("installed: {}", plist.display());
        Ok(Self(0))
    }
}

impl TryFrom<()> for CliUninstallService {
    type Error = io::Error;

    fn try_from((): ()) -> io::Result<Self> {
        let agent = LaunchAgent::default();
        let _ = UninstalledAgent::try_from(&agent)?;
        let plist = PathBuf::try_from(&agent)?;
        println!("uninstalled: {}", plist.display());
        Ok(Self(0))
    }
}

impl TryFrom<bool> for CliRemotePair {
    type Error = io::Error;

    fn try_from(reset: bool) -> io::Result<Self> {
        let agent = LaunchAgent::default();
        if reset {
            let remote = RemotePaths::current();
            let _ = BootedOutAgent::try_from(&agent);
            let _ = fs::remove_file(remote.relay_token());
            let _ = <()>::try_from(&RemoteAuthorizationStoreIo(
                &RemoteAuthorizationStore::default(),
            ));
            let _ = fs::remove_file(remote.relay_device());
            let _ = fs::remove_file(remote.relay_url());
            let _ = fs::remove_file(remote.relay_registration());
        }
        let prepared = PreparedPairing::try_from((
            &RemoteAuthorizationStore::default(),
            Duration::from_secs(5),
        ))?;
        let _ = RunningAgent::try_from((&agent, DaemonBinary::current()?.0.as_path()))?;
        let _ = RemoteExposureUpdated::try_from(Some(true))?;
        let relay_storage = RelayStorage(prepared.relay);
        let deadline = Instant::now() + Duration::from_secs(20);
        let pairing_url = loop {
            if let Some(pairing) = RelayPairingFn::from(&relay_storage)("", &prepared.pairing_token)
                .map_err(io::Error::other)?
            {
                break pairing.url;
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "{} has not registered this desktop yet",
                        relay_storage.0.as_ref()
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
        let store = RemoteAuthorizationStore::default();
        let devices = Vec::<AuthorizedDevice>::try_from(&RemoteAuthorizationStoreIo(&store))?;
        for device in devices {
            println!("{}\t{}", device.id.as_ref(), device.authorized_at_unix);
        }
        Ok(Self(0))
    }
}

impl TryFrom<&str> for CliRemoteRevoke {
    type Error = io::Error;

    fn try_from(client_id: &str) -> io::Result<Self> {
        let client_id = DeviceId::from(client_id);
        let store = RemoteAuthorizationStore::default();
        let io = RemoteAuthorizationStoreIo(&store);
        let revoked = RevokeDeviceFn::from(&io)(&client_id)?;
        if revoked {
            println!("revoked {}", client_id.as_ref());
            Ok(Self(0))
        } else {
            eprintln!("device not found: {}", client_id.as_ref());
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
        Self(Signal::is_alive(pid))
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
    use vmux_test::TempDir;

    use super::*;

    #[test]
    fn reconcile_plist_at_writes_when_missing() {
        let agent = LaunchAgent::from("dev");
        let directory = TempDir::new("vmux-svc-macos-missing").unwrap();
        let plist = directory.join("service.plist");
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");

        let rewrote =
            ReconciledPlist::try_from((&agent, plist.as_path(), bin.as_path(), log.as_path()))
                .expect("reconcile")
                .0;

        assert!(rewrote, "expected reconcile to report write");
        let on_disk = fs::read_to_string(&plist).expect("plist exists");
        assert_eq!(
            on_disk,
            PlistXmlFn::from(&agent)(bin.as_path(), log.as_path())
        );
    }

    #[test]
    fn reconcile_plist_at_rewrites_when_binary_path_drifts() {
        let agent = LaunchAgent::from("dev");
        let directory = TempDir::new("vmux-svc-macos-bin").unwrap();
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let old_bin = PathBuf::from("/old/worktree/target/debug/vmux_service");
        let new_bin = PathBuf::from("/new/worktree/target/debug/vmux_service");
        let plist = directory
            .write_file(
                "service.plist",
                PlistXmlFn::from(&agent)(old_bin.as_path(), log.as_path()),
            )
            .expect("seed plist");

        let rewrote =
            ReconciledPlist::try_from((&agent, plist.as_path(), new_bin.as_path(), log.as_path()))
                .expect("reconcile")
                .0;

        assert!(rewrote, "expected reconcile to rewrite drifted plist");
        let on_disk = fs::read_to_string(&plist).expect("plist exists");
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
        let agent = LaunchAgent::from("dev");
        let directory = TempDir::new("vmux-svc-macos-env").unwrap();
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let legacy_xml = PlistXmlFn::from(&agent)(bin.as_path(), log.as_path())
            .replace("VMUX_BUILD_PROFILE", "VMUX_PROFILE");
        let plist = directory
            .write_file("service.plist", &legacy_xml)
            .expect("seed legacy plist");

        let rewrote =
            ReconciledPlist::try_from((&agent, plist.as_path(), bin.as_path(), log.as_path()))
                .expect("reconcile")
                .0;

        assert!(
            rewrote,
            "expected reconcile to rewrite legacy env-var plist"
        );
        let on_disk = fs::read_to_string(&plist).expect("plist exists");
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
        let agent = LaunchAgent::from("dev");
        let directory = TempDir::new("vmux-svc-macos-noop").unwrap();
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let xml = PlistXmlFn::from(&agent)(bin.as_path(), log.as_path());
        let plist = directory
            .write_file("service.plist", &xml)
            .expect("seed matching plist");
        let mtime_before = fs::metadata(&plist)
            .expect("metadata")
            .modified()
            .expect("mtime");

        thread::sleep(Duration::from_millis(10));
        let rewrote =
            ReconciledPlist::try_from((&agent, plist.as_path(), bin.as_path(), log.as_path()))
                .expect("reconcile")
                .0;

        assert!(!rewrote, "expected reconcile to skip matching plist");
        let mtime_after = fs::metadata(&plist)
            .expect("metadata")
            .modified()
            .expect("mtime");
        assert_eq!(
            mtime_before, mtime_after,
            "plist should not have been touched"
        );
    }
}
