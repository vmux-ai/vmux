#[cfg(target_os = "linux")]
use std::fs::OpenOptions;
#[cfg(target_os = "linux")]
use std::future::Future;
#[cfg(target_os = "linux")]
use std::io;
#[cfg(target_os = "linux")]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(target_os = "linux")]
use std::os::unix::net::UnixStream;
#[cfg(target_os = "linux")]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::process::Child;
#[cfg(target_os = "linux")]
use std::time::Duration;

#[cfg(target_os = "linux")]
use vmux_profile::{ServicePaths, SessionEnvironment};

#[cfg(target_os = "linux")]
use super::ServicePlatform;
#[cfg(target_os = "linux")]
use super::unix::{AuthFileLock, RawStdinGuard, UnixPath, UnixProcess, UnixRawStdin};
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
pub(crate) struct Host;

#[cfg(target_os = "linux")]
pub(crate) struct ManagedAgent(Option<SystemdAgent>);

#[cfg(target_os = "linux")]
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

    fn process_is_alive(pid: i32) -> bool {
        UnixProcess(pid).is_alive()
    }

    fn terminate_process(pid: i32) -> io::Result<()> {
        UnixProcess(pid).terminate()
    }

    fn kill_process(pid: i32) -> io::Result<()> {
        UnixProcess(pid).kill()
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
            ManagedAgent(Some(SystemdAgent::for_profile("release")))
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
        agent.stop()?;
        Ok(true)
    }

    fn prepare_detached_spawn(_binary: &DaemonBinary) {}

    fn execute_registration(
        backend: &Backend,
        binary: &DaemonBinary,
    ) -> Result<(), RegistrationError> {
        for step in backend.registration_steps() {
            if matches!(step, RegistrationStep::EnsureLaunchAgent) {
                SystemdAgent::for_profile(ServicePaths::build_profile())
                    .ensure_running(&binary.0)
                    .map_err(RegistrationError::from)?;
            }
        }
        Ok(())
    }

    fn bootout_legacy_agent(_label: &str) {}

    fn exec_service_logs(log_path: &Path, follow: bool) -> io::Result<i32> {
        UnixPath(log_path).exec_service_logs(follow)
    }

    fn cli_before_stop() -> io::Result<()> {
        let detached = ServicePaths::build_profile() != "release"
            || SessionEnvironment::requires_inherited_service_environment();
        if !detached {
            SystemdAgent::current().stop()?;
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
            SystemdAgent::current().ensure_running(&binary.0)?;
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
        let path = SystemdAgent::current().install(&binary.0)?;
        println!("installed: {}", path.display());
        Ok(0)
    }

    fn cli_uninstall_service() -> io::Result<i32> {
        let path = SystemdAgent::current().uninstall()?;
        println!("uninstalled: {}", path.display());
        Ok(0)
    }

    fn cli_remote_pair(_reset: bool) -> io::Result<i32> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(2)
    }

    fn cli_remote_list() -> io::Result<i32> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(2)
    }

    fn cli_remote_revoke(_client_id: &str) -> io::Result<i32> {
        eprintln!("vmux remote is currently macOS-only");
        Ok(2)
    }

    #[cfg(test)]
    fn test_process_identity(pid: u32) -> Option<String> {
        test_proc::ProcStat(pid).starttime()
    }

    #[cfg(test)]
    fn test_process_alive(pid: u32, identity: &Option<String>) -> bool {
        if !UnixProcess(pid as i32).is_alive() {
            return false;
        }
        let stat = test_proc::ProcStat(pid);
        stat.state() != Some('Z') && stat.starttime() == *identity
    }

    #[cfg(test)]
    fn test_process_state_label(pid: u32) -> String {
        test_proc::ProcStat(pid)
            .state()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "gone".to_string())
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
