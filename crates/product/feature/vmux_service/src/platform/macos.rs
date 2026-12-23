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
use super::sm_app_service::AppService;
use super::unix::{self, AuthFileLock, RawStdinGuard};
use crate::bundle::{AppBundle, EMBEDDED_AGENT_PLIST};
use crate::cleanup::LegacyRegistrations;
use crate::pairing::PreparedPairing;
use crate::registry::{Backend, RegistrationError, RegistrationStep};
use crate::storage::service::ServiceFsIo;
use crate::{
    DaemonBinary, LaunchAgent, RemoteAuthorizationStore, RemoteAuthorizationStoreIo,
    RemoteExposureIo, RemotePaths,
};

pub(crate) struct Host;

pub(crate) struct ManagedAgent(Option<LaunchAgent>);

#[allow(unknown_lints, vmux_ecs_free_fn)]
fn real_uid() -> u32 {
    unsafe { libc::getuid() }
}

#[allow(unknown_lints, vmux_ecs_free_fn)]
fn run_launchctl(args: &[&OsStr]) -> io::Result<ExitStatus> {
    Command::new("launchctl").args(args).status()
}

#[allow(unknown_lints, vmux_ecs_free_fn)]
pub(crate) fn launchd_install(agent: &LaunchAgent, binary_path: &Path) -> io::Result<PathBuf> {
    let plist = agent.plist_path()?;
    fs::create_dir_all(ServicePaths::dir())?;
    fs::create_dir_all(ServicePaths::log_dir())?;
    let log = ServicePaths::current().log();
    launchd_reconcile_plist(agent, &plist, binary_path, &log)?;
    launchd_bootstrap(&plist)?;
    Ok(plist)
}

#[allow(unknown_lints, vmux_ecs_free_fn)]
pub(crate) fn launchd_uninstall(agent: &LaunchAgent) -> io::Result<()> {
    let plist = agent.plist_path()?;
    if plist.exists() {
        let _ = launchd_bootout(agent);
        ServiceFsIo::remove_file(&plist)?;
    }
    Ok(())
}

#[allow(unknown_lints, vmux_ecs_free_fn)]
pub(crate) fn launchd_bootout(agent: &LaunchAgent) -> io::Result<()> {
    let target = format!("gui/{}/{}", real_uid(), agent.label());
    let status = run_launchctl(&[OsStr::new("bootout"), OsStr::new(&target)])?;
    if !status.success() {
        tracing::warn!(code = ?status.code(), "launchctl bootout exited nonzero");
    }
    Ok(())
}

#[allow(unknown_lints, vmux_ecs_free_fn)]
pub(crate) fn launchd_ensure_running(agent: &LaunchAgent, binary_path: &Path) -> io::Result<()> {
    fs::create_dir_all(ServicePaths::dir())?;
    fs::create_dir_all(ServicePaths::log_dir())?;
    let plist = agent.plist_path()?;
    let log = ServicePaths::current().log();
    let rewrote = launchd_reconcile_plist(agent, &plist, binary_path, &log)?;
    if rewrote {
        let _ = launchd_bootout(agent);
    }
    launchd_bootstrap(&plist)?;
    launchd_kickstart(agent)
}

#[allow(unknown_lints, vmux_ecs_free_fn)]
pub(crate) fn launchd_kickstart(agent: &LaunchAgent) -> io::Result<()> {
    let uid = real_uid();
    let label = agent.label();
    let target = format!("gui/{uid}/{label}");
    let status = run_launchctl(&[
        OsStr::new("kickstart"),
        OsStr::new("-k"),
        OsStr::new(&target),
    ])?;
    if !status.success() {
        tracing::warn!(code = ?status.code(), "launchctl kickstart exited nonzero");
    }
    Ok(())
}

#[allow(unknown_lints, vmux_ecs_free_fn)]
pub(crate) fn launchd_reconcile_plist(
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

#[allow(unknown_lints, vmux_ecs_free_fn)]
fn launchd_bootstrap(plist: &Path) -> io::Result<()> {
    let domain = format!("gui/{}", real_uid());
    let status = run_launchctl(&[
        OsStr::new("bootstrap"),
        OsStr::new(&domain),
        plist.as_os_str(),
    ])?;
    if !status.success() {
        tracing::warn!(code = ?status.code(), "launchctl bootstrap exited nonzero");
    }
    Ok(())
}

impl ServicePlatform for Host {
    type LocalStream = UnixStream;
    type AuthFileLock = AuthFileLock;
    type RawStdinGuard = RawStdinGuard;
    type ManagedAgent = ManagedAgent;

    fn is_socket(path: &Path) -> io::Result<Option<bool>> {
        unix::is_socket(path)
    }

    fn apply_nonblocking_lock_flags(options: &mut OpenOptions) {
        unix::apply_nonblocking_lock_flags(options);
    }

    fn connect_local(path: &Path) -> io::Result<Self::LocalStream> {
        unix::connect_local(path)
    }

    fn connect_local_timeout(path: &Path, timeout: Duration) -> io::Result<Self::LocalStream> {
        unix::connect_local_timeout(path, timeout)
    }

    fn set_local_read_timeout(
        stream: &Self::LocalStream,
        timeout: Option<Duration>,
    ) -> io::Result<()> {
        unix::set_local_read_timeout(stream, timeout)
    }

    fn set_local_write_timeout(
        stream: &Self::LocalStream,
        timeout: Option<Duration>,
    ) -> io::Result<()> {
        unix::set_local_write_timeout(stream, timeout)
    }

    fn lock_authorization_file(path: &Path) -> io::Result<Self::AuthFileLock> {
        unix::lock_authorization_file(path)
    }

    fn spawn_detached(binary: &Path) -> io::Result<Child> {
        unix::spawn_detached(binary)
    }

    fn effective_uid() -> u32 {
        unix::effective_uid()
    }

    fn process_is_alive(pid: i32) -> bool {
        unix::process_is_alive(pid)
    }

    fn terminate_process(pid: i32) -> io::Result<()> {
        unix::terminate_process(pid)
    }

    fn kill_process(pid: i32) -> io::Result<()> {
        unix::kill_process(pid)
    }

    fn stdin_is_tty() -> bool {
        unix::stdin_is_tty()
    }

    fn enter_raw_stdin() -> Result<Self::RawStdinGuard, String> {
        unix::enter_raw_stdin()
    }

    fn read_raw_stdin(guard: &Self::RawStdinGuard) -> impl Future<Output = Option<Vec<u8>>> + Send {
        unix::read_raw_stdin(guard)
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
        launchd_bootout(agent)?;
        Ok(true)
    }

    fn prepare_detached_spawn(binary: &DaemonBinary) {
        if !SessionEnvironment::requires_inherited_service_environment()
            && AppBundle::try_from(binary.0.as_path()).is_ok()
            && let Err(error) = AppService::agent(EMBEDDED_AGENT_PLIST).unregister()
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
                    launchd_kickstart(&LaunchAgent::for_profile("release"))
                        .map_err(RegistrationError::from)
                }
                RegistrationStep::EnsureLaunchAgent => launchd_ensure_running(
                    &LaunchAgent::for_profile(ServicePaths::build_profile()),
                    &binary.0,
                )
                .map_err(RegistrationError::from),
            };
            step_result?;
        }
        Ok(())
    }

    fn bootout_legacy_agent(label: &str) {
        let uid = real_uid();
        let target = format!("gui/{uid}/{label}");
        let _ = run_launchctl(&[OsStr::new("bootout"), OsStr::new(&target)]);
    }

    fn exec_service_logs(log_path: &Path, follow: bool) -> io::Result<i32> {
        unix::exec_service_logs(log_path, follow)
    }

    fn cli_before_stop() -> io::Result<()> {
        let detached = ServicePaths::build_profile() != "release"
            || SessionEnvironment::requires_inherited_service_environment();
        if !detached {
            launchd_bootout(&LaunchAgent::current())?;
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
            launchd_ensure_running(&LaunchAgent::current(), &binary.0)?;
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
        let plist = launchd_install(&LaunchAgent::current(), &binary.0)?;
        println!("installed: {}", plist.display());
        Ok(0)
    }

    fn cli_uninstall_service() -> io::Result<i32> {
        let agent = LaunchAgent::current();
        launchd_uninstall(&agent)?;
        let plist = agent.plist_path()?;
        println!("uninstalled: {}", plist.display());
        Ok(0)
    }

    fn cli_remote_pair(reset: bool) -> io::Result<i32> {
        let agent = LaunchAgent::current();
        if reset {
            let remote = RemotePaths::current();
            let _ = launchd_bootout(&agent);
            let _ = fs::remove_file(remote.relay_token());
            let _ = RemoteAuthorizationStoreIo(&RemoteAuthorizationStore::current()).reset();
            let _ = fs::remove_file(remote.relay_device());
            let _ = fs::remove_file(remote.relay_url());
            let _ = fs::remove_file(remote.relay_registration());
        }
        let prepared =
            PreparedPairing::prepare(&RemoteAuthorizationStore::current(), Duration::from_secs(5))?;
        launchd_ensure_running(&agent, &DaemonBinary::current()?.0)?;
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
        unix::process_is_alive(pid as i32)
    }

    #[cfg(test)]
    fn test_process_state_label(_pid: u32) -> String {
        "n/a".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconcile_plist_at_writes_when_missing() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = tempfile::tempdir().unwrap();
        let plist = directory.path().join("service.plist");
        let _ = std::fs::remove_file(&plist);
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");

        let rewrote = launchd_reconcile_plist(&agent, &plist, &bin, &log).expect("reconcile");

        assert!(rewrote, "expected reconcile to report write");
        let on_disk = std::fs::read_to_string(&plist).expect("plist exists");
        assert_eq!(on_disk, agent.plist_xml(&bin, &log));
        let _ = std::fs::remove_file(&plist);
    }

    #[test]
    fn reconcile_plist_at_rewrites_when_binary_path_drifts() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = tempfile::tempdir().unwrap();
        let plist = directory.path().join("service.plist");
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let old_bin = PathBuf::from("/old/worktree/target/debug/vmux_service");
        let new_bin = PathBuf::from("/new/worktree/target/debug/vmux_service");
        std::fs::write(&plist, agent.plist_xml(&old_bin, &log)).expect("seed plist");

        let rewrote = launchd_reconcile_plist(&agent, &plist, &new_bin, &log).expect("reconcile");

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
        let _ = std::fs::remove_file(&plist);
    }

    #[test]
    fn reconcile_plist_at_rewrites_when_env_var_key_drifts() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = tempfile::tempdir().unwrap();
        let plist = directory.path().join("service.plist");
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let legacy_xml = agent
            .plist_xml(&bin, &log)
            .replace("VMUX_BUILD_PROFILE", "VMUX_PROFILE");
        std::fs::write(&plist, &legacy_xml).expect("seed legacy plist");

        let rewrote = launchd_reconcile_plist(&agent, &plist, &bin, &log).expect("reconcile");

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
        let _ = std::fs::remove_file(&plist);
    }

    #[test]
    fn reconcile_plist_at_no_op_when_matching() {
        let agent = LaunchAgent::for_profile("dev");
        let directory = tempfile::tempdir().unwrap();
        let plist = directory.path().join("service.plist");
        let bin = PathBuf::from("/usr/local/bin/vmux_service");
        let log = PathBuf::from("/tmp/vmux-dev.log");
        let xml = agent.plist_xml(&bin, &log);
        std::fs::write(&plist, &xml).expect("seed matching plist");
        let mtime_before = std::fs::metadata(&plist)
            .expect("metadata")
            .modified()
            .expect("mtime");

        std::thread::sleep(std::time::Duration::from_millis(10));
        let rewrote = launchd_reconcile_plist(&agent, &plist, &bin, &log).expect("reconcile");

        assert!(!rewrote, "expected reconcile to skip matching plist");
        let mtime_after = std::fs::metadata(&plist)
            .expect("metadata")
            .modified()
            .expect("mtime");
        assert_eq!(
            mtime_before, mtime_after,
            "plist should not have been touched"
        );
        let _ = std::fs::remove_file(&plist);
    }
}
