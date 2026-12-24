use std::fs::OpenOptions;
use std::future::Future;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::Child;
use std::time::Duration;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

use crate::DaemonBinary;
use crate::registry::{Backend, RegistrationError};

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(any(target_os = "linux", test))]
mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(target_os = "macos")]
pub mod sm_app_service;
#[cfg(not(target_os = "macos"))]
pub mod sm_app_service {}
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod unix;
#[cfg(any(target_os = "windows", test))]
mod windows;

pub(crate) trait ServicePlatform {
    type LocalStream: Read + Write;
    type AuthFileLock;
    type RawStdinGuard: Send + Sync;
    type ManagedAgent: Send + Sync;

    fn is_socket(path: &Path) -> io::Result<Option<bool>>;

    fn apply_nonblocking_lock_flags(options: &mut OpenOptions);

    fn connect_local(path: &Path) -> io::Result<Self::LocalStream>;

    fn connect_local_timeout(path: &Path, timeout: Duration) -> io::Result<Self::LocalStream>;

    fn set_local_read_timeout(
        stream: &Self::LocalStream,
        timeout: Option<Duration>,
    ) -> io::Result<()>;

    fn set_local_write_timeout(
        stream: &Self::LocalStream,
        timeout: Option<Duration>,
    ) -> io::Result<()>;

    fn lock_authorization_file(path: &Path) -> io::Result<Self::AuthFileLock>;

    fn spawn_detached(binary: &Path) -> io::Result<Child>;

    fn effective_uid() -> u32;

    fn process_is_alive(pid: i32) -> bool {
        u32::try_from(pid).is_ok_and(vmux_process::ProcessSignal::is_alive)
    }

    fn terminate_process(pid: i32) -> io::Result<()> {
        Self::send_process_signal(pid, vmux_process::ProcessSignal::terminate)
    }

    fn kill_process(pid: i32) -> io::Result<()> {
        Self::send_process_signal(pid, vmux_process::ProcessSignal::kill)
    }

    fn send_process_signal(
        pid: i32,
        send: fn(u32) -> Result<vmux_process::SignalDelivery, vmux_process::ProcessSignalError>,
    ) -> io::Result<()> {
        let Ok(raw_pid) = u32::try_from(pid) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to signal non-process pid",
            ));
        };
        match send(raw_pid) {
            Ok(_) => Ok(()),
            Err(vmux_process::ProcessSignalError::InvalidPid(_)) => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to signal non-process pid",
            )),
            Err(
                vmux_process::ProcessSignalError::PermissionDenied { source, .. }
                | vmux_process::ProcessSignalError::Failed { source, .. },
            ) => Err(source),
            Err(vmux_process::ProcessSignalError::Unsupported { .. }) => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "process signaling is not supported on this platform",
            )),
        }
    }

    fn stdin_is_tty() -> bool;

    fn enter_raw_stdin() -> Result<Self::RawStdinGuard, String>;

    fn read_raw_stdin(guard: &Self::RawStdinGuard) -> impl Future<Output = Option<Vec<u8>>> + Send;

    fn default_managed_agent() -> Self::ManagedAgent;

    #[cfg(test)]
    fn unmanaged_agent() -> Self::ManagedAgent;

    fn bootout_managed_agent(agent: &Self::ManagedAgent) -> io::Result<bool>;

    fn prepare_detached_spawn(binary: &DaemonBinary);

    fn execute_registration(
        backend: &Backend,
        binary: &DaemonBinary,
    ) -> Result<(), RegistrationError>;

    fn bootout_legacy_agent(label: &str);

    fn exec_service_logs(log_path: &Path, follow: bool) -> io::Result<i32>;

    fn cli_before_stop() -> io::Result<()>;

    fn cli_start_service(
        is_live: fn() -> bool,
        wait_live: fn() -> io::Result<()>,
    ) -> io::Result<i32>;

    fn cli_restart_service(
        stop: fn() -> io::Result<()>,
        is_live: fn() -> bool,
        wait_live: fn() -> io::Result<()>,
    ) -> io::Result<i32>;

    fn cli_install_service() -> io::Result<i32>;

    fn cli_uninstall_service() -> io::Result<i32>;

    fn cli_remote_pair(reset: bool) -> io::Result<i32>;

    fn cli_remote_list() -> io::Result<i32>;

    fn cli_remote_revoke(client_id: &str) -> io::Result<i32>;

    #[cfg(test)]
    fn test_process_identity(pid: u32) -> Option<String>;

    #[cfg(test)]
    fn test_process_alive(pid: u32, identity: &Option<String>) -> bool;

    #[cfg(test)]
    fn test_process_state_label(pid: u32) -> String;
}
