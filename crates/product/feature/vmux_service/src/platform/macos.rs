use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::future::Future;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

use vmux_profile::{ServicePaths, SessionEnvironment};
use vmux_transport::DeviceId;

use super::ServicePlatform;
use super::sm_app_service::AppService;
use super::unix::{AuthFileLock, RawStdinGuard, UnixPath, UnixRawStdin};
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

pub(crate) struct Host;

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

impl ServicePlatform for Host {
    type LocalStream = UnixStream;
    type AuthFileLock = AuthFileLock;
    type RawStdinGuard = RawStdinGuard;
    type ManagedAgent = ManagedAgent;

    fn is_socket(path: &Path) -> io::Result<Option<bool>> {
        UnixPath(path).is_socket()
    }

    fn apply_nonblocking_lock_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    fn connect_local(path: &Path) -> io::Result<Self::LocalStream> {
        UnixPath(path).connect_local()
    }

    fn connect_local_timeout(path: &Path, timeout: Duration) -> io::Result<Self::LocalStream> {
        UnixPath(path).connect_local_timeout(timeout)
    }

    fn set_local_read_timeout(
        stream: &Self::LocalStream,
        timeout: Option<Duration>,
    ) -> io::Result<()> {
        stream.set_read_timeout(timeout)
    }

    fn set_local_write_timeout(
        stream: &Self::LocalStream,
        timeout: Option<Duration>,
    ) -> io::Result<()> {
        stream.set_write_timeout(timeout)
    }

    fn lock_authorization_file(path: &Path) -> io::Result<Self::AuthFileLock> {
        AuthFileLock::new(path)
    }

    fn spawn_detached(binary: &Path) -> io::Result<Child> {
        UnixPath(binary).spawn_detached()
    }

    fn effective_uid() -> u32 {
        unsafe { libc::geteuid() }
    }

    fn stdin_is_tty() -> bool {
        unsafe { libc::isatty(libc::STDIN_FILENO) != 0 && libc::isatty(libc::STDOUT_FILENO) != 0 }
    }

    fn enter_raw_stdin() -> Result<Self::RawStdinGuard, String> {
        RawStdinGuard::new()
    }

    fn read_raw_stdin(guard: &Self::RawStdinGuard) -> impl Future<Output = Option<Vec<u8>>> + Send {
        UnixRawStdin(guard).read()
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
        LaunchdAgent(agent).bootout()?;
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
        Ok(())
    }

    fn bootout_legacy_agent(label: &str) {
        let target = format!("gui/{}/{label}", unsafe { libc::getuid() });
        let _ = LaunchctlArgs(&[OsStr::new("bootout"), OsStr::new(&target)]).run();
    }

    fn exec_service_logs(log_path: &Path, follow: bool) -> io::Result<i32> {
        UnixPath(log_path).exec_service_logs(follow)
    }

    fn cli_before_stop() -> io::Result<()> {
        let detached = ServicePaths::build_profile() != "release"
            || SessionEnvironment::requires_inherited_service_environment();
        if !detached {
            LaunchdAgent(&LaunchAgent::current()).bootout()?;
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
            LaunchdAgent(&LaunchAgent::current()).ensure_running(&binary.0)?;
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
        let plist = LaunchdAgent(&LaunchAgent::current()).install(&binary.0)?;
        println!("installed: {}", plist.display());
        Ok(0)
    }

    fn cli_uninstall_service() -> io::Result<i32> {
        let agent = LaunchAgent::current();
        LaunchdAgent(&agent).uninstall()?;
        let plist = agent.plist_path()?;
        println!("uninstalled: {}", plist.display());
        Ok(0)
    }

    fn cli_remote_pair(reset: bool) -> io::Result<i32> {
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
            std::thread::sleep(Duration::from_millis(100));
        };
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
        vmux_process::ProcessSignal::is_alive(pid)
    }

    #[cfg(test)]
    fn test_process_state_label(_pid: u32) -> String {
        "n/a".to_string()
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
