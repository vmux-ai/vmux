#[cfg(target_os = "windows")]
use std::fs::{File, OpenOptions};
#[cfg(target_os = "windows")]
use std::future::Future;
#[cfg(target_os = "windows")]
use std::io;
#[cfg(target_os = "windows")]
use std::path::Path;
#[cfg(target_os = "windows")]
use std::process::Child;
#[cfg(target_os = "windows")]
use std::time::Duration;

#[cfg(target_os = "windows")]
use vmux_profile::{ServicePaths, SessionEnvironment};

#[cfg(target_os = "windows")]
use super::ServicePlatform;
#[cfg(target_os = "windows")]
use crate::DaemonBinary;
#[cfg(target_os = "windows")]
use crate::registry::{Backend, RegistrationError, RegistrationStep};
#[cfg(target_os = "windows")]
use win32::{
    AuthFileLock, RawStdinGuard, Win32Console, Win32FileLock, Win32NamedPipe, Win32Process,
    WindowsStartupAgent,
};

mod pipe_codec;
mod startup_spec;
#[cfg(target_os = "windows")]
mod win32;

#[cfg(target_os = "windows")]
pub(crate) struct Host;

#[cfg(target_os = "windows")]
pub(crate) struct ManagedAgent(Option<WindowsStartupAgent>);

#[cfg(target_os = "windows")]
impl ServicePlatform for Host {
    type LocalStream = File;
    type AuthFileLock = AuthFileLock;
    type RawStdinGuard = RawStdinGuard;
    type ManagedAgent = ManagedAgent;

    fn is_socket(path: &Path) -> io::Result<Option<bool>> {
        Win32NamedPipe::is_socket(path)
    }

    fn apply_nonblocking_lock_flags(options: &mut OpenOptions) {
        Win32FileLock::apply_flags(options);
    }

    fn connect_local(path: &Path) -> io::Result<Self::LocalStream> {
        Win32NamedPipe::from_path(path)?.connect()
    }

    fn connect_local_timeout(path: &Path, timeout: Duration) -> io::Result<Self::LocalStream> {
        Win32NamedPipe::from_path(path)?.connect_timeout(timeout)
    }

    fn set_local_read_timeout(
        _stream: &Self::LocalStream,
        _timeout: Option<Duration>,
    ) -> io::Result<()> {
        Ok(())
    }

    fn set_local_write_timeout(
        _stream: &Self::LocalStream,
        _timeout: Option<Duration>,
    ) -> io::Result<()> {
        Ok(())
    }

    fn lock_authorization_file(path: &Path) -> io::Result<Self::AuthFileLock> {
        Win32FileLock::new(path).acquire()
    }

    fn spawn_detached(binary: &Path) -> io::Result<Child> {
        Win32Process::spawn_detached(binary)
    }

    fn effective_uid() -> u32 {
        0
    }

    fn process_is_alive(pid: i32) -> bool {
        Win32Process(pid).is_alive()
    }

    fn terminate_process(pid: i32) -> io::Result<()> {
        Win32Process(pid).terminate()
    }

    fn kill_process(pid: i32) -> io::Result<()> {
        Win32Process(pid).terminate()
    }

    fn stdin_is_tty() -> bool {
        Win32Console::is_tty()
    }

    fn enter_raw_stdin() -> Result<Self::RawStdinGuard, String> {
        Win32Console::enter_raw()
    }

    fn read_raw_stdin(guard: &Self::RawStdinGuard) -> impl Future<Output = Option<Vec<u8>>> + Send {
        Win32Console::read_raw(guard)
    }

    fn default_managed_agent() -> Self::ManagedAgent {
        if ServicePaths::build_profile() == "release"
            && !SessionEnvironment::requires_inherited_service_environment()
        {
            ManagedAgent(Some(WindowsStartupAgent::for_profile("release")))
        } else {
            ManagedAgent(None)
        }
    }

    #[cfg(test)]
    fn unmanaged_agent() -> Self::ManagedAgent {
        ManagedAgent(None)
    }

    fn bootout_managed_agent(agent: &Self::ManagedAgent) -> io::Result<bool> {
        Ok(agent.0.is_some())
    }

    fn prepare_detached_spawn(_binary: &DaemonBinary) {}

    fn execute_registration(
        backend: &Backend,
        binary: &DaemonBinary,
    ) -> Result<(), RegistrationError> {
        for step in backend.registration_steps() {
            if matches!(step, RegistrationStep::EnsureLaunchAgent) {
                WindowsStartupAgent::for_profile(ServicePaths::build_profile())
                    .ensure_running(&binary.0)
                    .map_err(RegistrationError::from)?;
            }
        }
        Ok(())
    }

    fn bootout_legacy_agent(_label: &str) {}

    fn exec_service_logs(log_path: &Path, follow: bool) -> io::Result<i32> {
        WindowsStartupAgent::exec_logs(log_path, follow)
    }

    fn cli_before_stop() -> io::Result<()> {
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
            WindowsStartupAgent::current().ensure_running(&binary.0)?;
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
        let target = WindowsStartupAgent::current().install(&binary.0)?;
        println!("installed: {}", target.display());
        Ok(0)
    }

    fn cli_uninstall_service() -> io::Result<i32> {
        let target = WindowsStartupAgent::current().uninstall()?;
        println!("uninstalled: {}", target.display());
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
    fn test_process_identity(_pid: u32) -> Option<String> {
        None
    }

    #[cfg(test)]
    fn test_process_alive(pid: u32, _identity: &Option<String>) -> bool {
        Win32Process(pid as i32).is_alive()
    }

    #[cfg(test)]
    fn test_process_state_label(pid: u32) -> String {
        if Win32Process(pid as i32).is_alive() {
            "alive".to_string()
        } else {
            "gone".to_string()
        }
    }
}
