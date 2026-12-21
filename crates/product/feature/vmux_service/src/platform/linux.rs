#[cfg(test)]
use std::fs;
use std::fs::OpenOptions;
use std::future::Future;
use std::io;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Child;
use std::time::Duration;

use super::ServicePlatform;
use super::unix::{AuthFileLock, RawStdinGuard, UnixHost, UnixServicePlatform};
use crate::DaemonBinary;
use crate::registry::{Backend, RegistrationError};

pub(crate) struct Host;

pub(crate) struct ManagedAgent;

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
        ManagedAgent
    }

    #[cfg(test)]
    fn unmanaged_agent() -> Self::ManagedAgent {
        ManagedAgent
    }

    fn bootout_managed_agent(_agent: &Self::ManagedAgent) -> io::Result<bool> {
        Ok(false)
    }

    fn prepare_detached_spawn(_binary: &DaemonBinary) {}

    fn execute_registration(
        _backend: &Backend,
        _binary: &DaemonBinary,
    ) -> Result<(), RegistrationError> {
        Ok(())
    }

    fn bootout_legacy_agent(_label: &str) {}

    fn exec_service_logs(log_path: &Path, follow: bool) -> io::Result<i32> {
        UnixHost::exec_service_logs(log_path, follow)
    }

    fn cli_before_stop() -> io::Result<()> {
        Ok(())
    }

    fn cli_start_service(
        _is_live: fn() -> bool,
        _wait_live: fn() -> io::Result<()>,
    ) -> io::Result<i32> {
        eprintln!("vmux service: launchd commands are macOS-only");
        Ok(2)
    }

    fn cli_restart_service(
        _stop: fn() -> io::Result<()>,
        _is_live: fn() -> bool,
        _wait_live: fn() -> io::Result<()>,
    ) -> io::Result<i32> {
        eprintln!("vmux service: launchd commands are macOS-only");
        Ok(2)
    }

    fn cli_install_service() -> io::Result<i32> {
        eprintln!("vmux service: launchd commands are macOS-only");
        Ok(2)
    }

    fn cli_uninstall_service() -> io::Result<i32> {
        eprintln!("vmux service: launchd commands are macOS-only");
        Ok(2)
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
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        stat.rsplit_once(')')?
            .1
            .split_whitespace()
            .nth(19)
            .map(str::to_string)
    }

    #[cfg(test)]
    fn test_process_alive(pid: u32, identity: &Option<String>) -> bool {
        if !UnixHost::process_is_alive(pid as i32) {
            return false;
        }
        let Ok(stat) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
            return false;
        };
        let Some((_, rest)) = stat.rsplit_once(')') else {
            return false;
        };
        let state = rest.trim_start().chars().next();
        if state == Some('Z') {
            return false;
        }
        let starttime = rest.split_whitespace().nth(19).map(str::to_string);
        starttime == *identity
    }

    #[cfg(test)]
    fn test_process_state_label(pid: u32) -> String {
        fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|stat| {
                stat.rsplit_once(')')
                    .and_then(|(_, rest)| rest.trim_start().chars().next())
            })
            .map(|c| c.to_string())
            .unwrap_or_else(|| "gone".to_string())
    }
}
