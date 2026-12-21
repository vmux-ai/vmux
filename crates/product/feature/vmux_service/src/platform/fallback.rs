use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::Child;
use std::time::Duration;

use super::ServicePlatform;
use crate::DaemonBinary;
use crate::registry::{Backend, RegistrationError};

pub(crate) struct Host;

pub(crate) struct LocalStream;

impl Read for LocalStream {
    fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local service stream is not supported on this platform",
        ))
    }
}

impl Write for LocalStream {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local service stream is not supported on this platform",
        ))
    }

    fn flush(&mut self) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local service stream is not supported on this platform",
        ))
    }
}

pub(crate) struct AuthFileLock;

pub(crate) struct RawStdinGuard;

pub(crate) struct ManagedAgent;

impl ServicePlatform for Host {
    type LocalStream = LocalStream;
    type AuthFileLock = AuthFileLock;
    type RawStdinGuard = RawStdinGuard;
    type ManagedAgent = ManagedAgent;

    fn is_socket(_path: &Path) -> io::Result<Option<bool>> {
        Ok(None)
    }

    fn apply_nonblocking_lock_flags(_options: &mut OpenOptions) {}

    fn connect_local(_path: &Path) -> io::Result<Self::LocalStream> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local service connection is not supported on this platform",
        ))
    }

    fn connect_local_timeout(_path: &Path, _timeout: Duration) -> io::Result<Self::LocalStream> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "local service connection is not supported on this platform",
        ))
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

    fn lock_authorization_file(_path: &Path) -> io::Result<Self::AuthFileLock> {
        Ok(AuthFileLock)
    }

    fn spawn_detached(_binary: &Path) -> io::Result<Child> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "detached service spawn is not supported on this platform",
        ))
    }

    fn effective_uid() -> u32 {
        0
    }

    fn process_is_alive(_pid: i32) -> bool {
        false
    }

    fn terminate_process(pid: i32) -> io::Result<()> {
        if pid <= 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to signal non-process pid",
            ));
        }
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "process signaling is not supported on this platform",
        ))
    }

    fn kill_process(pid: i32) -> io::Result<()> {
        if pid <= 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to signal non-process pid",
            ));
        }
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "process signaling is not supported on this platform",
        ))
    }

    fn stdin_is_tty() -> bool {
        false
    }

    fn enter_raw_stdin() -> Result<Self::RawStdinGuard, String> {
        Err("vmux session attach requires a Unix terminal".to_string())
    }

    async fn read_raw_stdin(_guard: &Self::RawStdinGuard) -> Option<Vec<u8>> {
        None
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

    fn exec_service_logs(_log_path: &Path, _follow: bool) -> io::Result<i32> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "service logs command is not supported on this platform",
        ))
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
    fn test_process_identity(_pid: u32) -> Option<String> {
        None
    }

    #[cfg(test)]
    fn test_process_alive(_pid: u32, _identity: &Option<String>) -> bool {
        false
    }

    #[cfg(test)]
    fn test_process_state_label(_pid: u32) -> String {
        "n/a".to_string()
    }
}
