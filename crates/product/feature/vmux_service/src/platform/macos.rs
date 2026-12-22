use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::future::Future;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::time::Duration;

use vmux_profile::{ServicePaths, SessionEnvironment};
use vmux_transport::DeviceId;

use super::ServicePlatform;
use super::unix::{AuthFileLock, RawStdinGuard, UnixHost, UnixServicePlatform};
use crate::bundle::{AppBundle, EMBEDDED_AGENT_PLIST};
use crate::cleanup::LegacyRegistrations;
use crate::pairing::PreparedPairing;
use crate::registry::{Backend, RegistrationError, RegistrationStep};
use crate::sm_app_service::{AgentService, MainAppService};
use crate::storage::service::ServiceFsIo;
use crate::{
    DaemonBinary, LaunchAgent, RemoteAuthorizationStore, RemoteAuthorizationStoreIo,
    RemoteExposureIo, RemotePaths,
};

pub(crate) struct Host;

pub(crate) struct ManagedAgent(Option<LaunchAgent>);

pub(crate) trait MacosServicePlatform {
    fn real_uid() -> u32;

    fn run_launchctl(args: &[&OsStr]) -> io::Result<ExitStatus>;

    fn launchd_install(agent: &LaunchAgent, binary_path: &Path) -> io::Result<PathBuf>;

    fn launchd_uninstall(agent: &LaunchAgent) -> io::Result<()>;

    fn launchd_bootout(agent: &LaunchAgent) -> io::Result<()>;

    fn launchd_ensure_running(agent: &LaunchAgent, binary_path: &Path) -> io::Result<()>;

    fn launchd_kickstart(agent: &LaunchAgent) -> io::Result<()>;

    fn launchd_reconcile_plist(
        agent: &LaunchAgent,
        plist: &Path,
        binary_path: &Path,
        log_path: &Path,
    ) -> io::Result<bool>;

    fn launchd_bootstrap(plist: &Path) -> io::Result<()>;
}

impl MacosServicePlatform for Host {
    fn real_uid() -> u32 {
        unsafe { libc::getuid() }
    }

    fn run_launchctl(args: &[&OsStr]) -> io::Result<ExitStatus> {
        Command::new("launchctl").args(args).status()
    }

    fn launchd_install(agent: &LaunchAgent, binary_path: &Path) -> io::Result<PathBuf> {
        let plist = agent.plist_path()?;
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let log = ServicePaths::current().log();
        Self::launchd_reconcile_plist(agent, &plist, binary_path, &log)?;
        Self::launchd_bootstrap(&plist)?;
        Ok(plist)
    }

    fn launchd_uninstall(agent: &LaunchAgent) -> io::Result<()> {
        let plist = agent.plist_path()?;
        if plist.exists() {
            let _ = Self::launchd_bootout(agent);
            ServiceFsIo::remove_file(&plist)?;
        }
        Ok(())
    }

    fn launchd_bootout(agent: &LaunchAgent) -> io::Result<()> {
        let target = format!("gui/{}/{}", Self::real_uid(), agent.label());
        let status = Self::run_launchctl(&[OsStr::new("bootout"), OsStr::new(&target)])?;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl bootout exited nonzero");
        }
        Ok(())
    }

    fn launchd_ensure_running(agent: &LaunchAgent, binary_path: &Path) -> io::Result<()> {
        fs::create_dir_all(ServicePaths::dir())?;
        fs::create_dir_all(ServicePaths::log_dir())?;
        let plist = agent.plist_path()?;
        let log = ServicePaths::current().log();
        let rewrote = Self::launchd_reconcile_plist(agent, &plist, binary_path, &log)?;
        if rewrote {
            let _ = Self::launchd_bootout(agent);
        }
        Self::launchd_bootstrap(&plist)?;
        Self::launchd_kickstart(agent)
    }

    fn launchd_kickstart(agent: &LaunchAgent) -> io::Result<()> {
        let uid = Self::real_uid();
        let label = agent.label();
        let target = format!("gui/{uid}/{label}");
        let status = Self::run_launchctl(&[
            OsStr::new("kickstart"),
            OsStr::new("-k"),
            OsStr::new(&target),
        ])?;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl kickstart exited nonzero");
        }
        Ok(())
    }

    fn launchd_reconcile_plist(
        agent: &LaunchAgent,
        plist: &Path,
        binary_path: &Path,
        log_path: &Path,
    ) -> io::Result<bool> {
        let desired = agent.plist_xml(binary_path, log_path);
        let current = match ServiceFsIo::read_to_string(plist) {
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
        ServiceFsIo::write(plist, desired)?;
        Ok(true)
    }

    fn launchd_bootstrap(plist: &Path) -> io::Result<()> {
        let domain = format!("gui/{}", Self::real_uid());
        let status = Self::run_launchctl(&[
            OsStr::new("bootstrap"),
            OsStr::new(&domain),
            plist.as_os_str(),
        ])?;
        if !status.success() {
            tracing::warn!(code = ?status.code(), "launchctl bootstrap exited nonzero");
        }
        Ok(())
    }
}

impl ServicePlatform for Host {
    type LocalStream = UnixStream;
    type AuthFileLock = AuthFileLock;
    type RawStdinGuard = RawStdinGuard;
    type ManagedAgent = ManagedAgent;

    fn is_socket(path: &Path) -> io::Result<Option<bool>> {
        UnixHost::is_socket(path)
    }

    fn apply_nonblocking_lock_flags(options: &mut OpenOptions) {
        UnixHost::apply_nonblocking_lock_flags(options);
    }

    fn connect_local(path: &Path) -> io::Result<Self::LocalStream> {
        UnixHost::connect_local(path)
    }

    fn connect_local_timeout(path: &Path, timeout: Duration) -> io::Result<Self::LocalStream> {
        UnixHost::connect_local_timeout(path, timeout)
    }

    fn set_local_read_timeout(
        stream: &Self::LocalStream,
        timeout: Option<Duration>,
    ) -> io::Result<()> {
        UnixHost::set_local_read_timeout(stream, timeout)
    }

    fn set_local_write_timeout(
        stream: &Self::LocalStream,
        timeout: Option<Duration>,
    ) -> io::Result<()> {
        UnixHost::set_local_write_timeout(stream, timeout)
    }

    fn lock_authorization_file(path: &Path) -> io::Result<Self::AuthFileLock> {
        UnixHost::lock_authorization_file(path)
    }

    fn spawn_detached(binary: &Path) -> io::Result<Child> {
        UnixHost::spawn_detached(binary)
    }

    fn effective_uid() -> u32 {
        UnixHost::effective_uid()
    }

    fn process_is_alive(pid: i32) -> bool {
        UnixHost::process_is_alive(pid)
    }

    fn terminate_process(pid: i32) -> io::Result<()> {
        UnixHost::terminate_process(pid)
    }

    fn kill_process(pid: i32) -> io::Result<()> {
        UnixHost::kill_process(pid)
    }

    fn stdin_is_tty() -> bool {
        UnixHost::stdin_is_tty()
    }

    fn enter_raw_stdin() -> Result<Self::RawStdinGuard, String> {
        UnixHost::enter_raw_stdin()
    }

    fn read_raw_stdin(guard: &Self::RawStdinGuard) -> impl Future<Output = Option<Vec<u8>>> + Send {
        UnixHost::read_raw_stdin(guard)
    }

    fn default_managed_agent() -> Self::ManagedAgent {
        if ServicePaths::build_profile() == "release"
            && !SessionEnvironment::requires_inherited_service_environment()
        {
            ManagedAgent(Some(LaunchAgent::for_profile("release")))
        } else {
            ManagedAgent(None)
        }
    }

    #[cfg(test)]
    fn unmanaged_agent() -> Self::ManagedAgent {
        ManagedAgent(None)
    }

    fn bootout_managed_agent(agent: &Self::ManagedAgent) -> io::Result<bool> {
        let Some(agent) = &agent.0 else {
            return Ok(false);
        };
        agent.bootout()?;
        Ok(true)
    }

    fn prepare_detached_spawn(binary: &DaemonBinary) {
        if !SessionEnvironment::requires_inherited_service_environment()
            && AppBundle::try_from(binary.0.as_path()).is_ok()
            && let Err(error) = AgentService::new(EMBEDDED_AGENT_PLIST).unregister()
        {
            tracing::debug!(%error, "unregister embedded agent before detached spawn");
        }
    }

    fn execute_registration(
        backend: &Backend,
        binary: &DaemonBinary,
    ) -> Result<(), RegistrationError> {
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
                    if let Err(e) = MainAppService::unregister() {
                        tracing::debug!(%e, "unregister main app login item (ignored)");
                    }
                    Ok(())
                }
                RegistrationStep::UnregisterEmbeddedAgent => {
                    let agent = AgentService::new(EMBEDDED_AGENT_PLIST);
                    if let Err(e) = agent.unregister() {
                        tracing::debug!(%e, "unregister embedded agent (ignored)");
                    }
                    Ok(())
                }
                RegistrationStep::RegisterEmbeddedAgent => AgentService::new(EMBEDDED_AGENT_PLIST)
                    .register()
                    .map_err(RegistrationError::from),
                RegistrationStep::KickstartEmbeddedAgent => LaunchAgent::for_profile("release")
                    .kickstart()
                    .map_err(RegistrationError::from),
                RegistrationStep::EnsureLaunchAgent => {
                    LaunchAgent::for_profile(ServicePaths::build_profile())
                        .ensure_running(&binary.0)
                        .map_err(RegistrationError::from)
                }
            };
            step_result?;
        }
        Ok(())
    }

    fn bootout_legacy_agent(label: &str) {
        let uid = Self::real_uid();
        let target = format!("gui/{uid}/{label}");
        let _ = Self::run_launchctl(&[OsStr::new("bootout"), OsStr::new(&target)]);
    }

    fn exec_service_logs(log_path: &Path, follow: bool) -> io::Result<i32> {
        UnixHost::exec_service_logs(log_path, follow)
    }

    fn cli_before_stop() -> io::Result<()> {
        let detached = ServicePaths::build_profile() != "release"
            || SessionEnvironment::requires_inherited_service_environment();
        if !detached {
            LaunchAgent::current().bootout()?;
        }
        Ok(())
    }

    fn cli_start_service(
        is_live: fn() -> bool,
        wait_live: fn() -> io::Result<()>,
    ) -> io::Result<i32> {
        if is_live() {
            return Ok(0);
        }
        let binary = DaemonBinary::current()?;
        let detached = ServicePaths::build_profile() != "release"
            || SessionEnvironment::requires_inherited_service_environment();
        if detached {
            vmux_job::process::Reaper::start(Self::spawn_detached(&binary.0)?)?;
        } else {
            LaunchAgent::current().ensure_running(&binary.0)?;
        }
        wait_live()?;
        Ok(0)
    }

    fn cli_restart_service(
        stop: fn() -> io::Result<()>,
        is_live: fn() -> bool,
        wait_live: fn() -> io::Result<()>,
    ) -> io::Result<i32> {
        stop()?;
        Self::cli_start_service(is_live, wait_live)
    }

    fn cli_install_service() -> io::Result<i32> {
        let binary = DaemonBinary::current()?;
        let plist = LaunchAgent::current().install(&binary.0)?;
        println!("installed: {}", plist.display());
        Ok(0)
    }

    fn cli_uninstall_service() -> io::Result<i32> {
        let agent = LaunchAgent::current();
        agent.uninstall()?;
        let plist = agent.plist_path()?;
        println!("uninstalled: {}", plist.display());
        Ok(0)
    }

    fn cli_remote_pair(reset: bool) -> io::Result<i32> {
        let agent = LaunchAgent::current();
        if reset {
            let remote = RemotePaths::current();
            let _ = agent.bootout();
            let _ = fs::remove_file(remote.relay_token());
            let _ = RemoteAuthorizationStoreIo(&RemoteAuthorizationStore::current()).reset();
            let _ = fs::remove_file(remote.relay_device());
            let _ = fs::remove_file(remote.relay_url());
            let _ = fs::remove_file(remote.relay_registration());
        }
        let prepared =
            PreparedPairing::prepare(&RemoteAuthorizationStore::current(), Duration::from_secs(5))?;
        agent.ensure_running(&DaemonBinary::current()?.0)?;
        RemoteExposureIo::set_enabled(true)?;
        let pairing_url = prepared.relay.wait_for_pairing(
            "",
            &prepared.pairing_token,
            Duration::from_secs(20),
        )?;
        println!("paste into Vmux Remote: {pairing_url}");
        Ok(0)
    }

    fn cli_remote_list() -> io::Result<i32> {
        let devices = RemoteAuthorizationStoreIo(&RemoteAuthorizationStore::current()).devices()?;
        for device in devices {
            println!("{}\t{}", device.id.as_str(), device.authorized_at_unix);
        }
        Ok(0)
    }

    fn cli_remote_revoke(client_id: &str) -> io::Result<i32> {
        let client_id = DeviceId::new(client_id);
        let revoked =
            RemoteAuthorizationStoreIo(&RemoteAuthorizationStore::current()).revoke(&client_id)?;
        if revoked {
            println!("revoked {}", client_id.as_str());
            Ok(0)
        } else {
            eprintln!("device not found: {}", client_id.as_str());
            Ok(1)
        }
    }

    #[cfg(test)]
    fn test_process_identity(_pid: u32) -> Option<String> {
        None
    }

    #[cfg(test)]
    fn test_process_alive(pid: u32, _identity: &Option<String>) -> bool {
        UnixHost::process_is_alive(pid as i32)
    }

    #[cfg(test)]
    fn test_process_state_label(_pid: u32) -> String {
        "n/a".to_string()
    }
}
