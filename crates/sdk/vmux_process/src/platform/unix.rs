use std::ffi::{CString, OsString};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, MasterPty, NativePtySystem, PtySize, PtySystem};
use tokio::runtime::Handle as TokioHandle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use vmux_api::protocol::ProcessId;
use vmux_job::process::{BoundedProcess, BoundedProcessOptions};

use super::ProcessPlatform;
use crate::login_shell::{CurrentProcessEnv, ProcessEnvConfig};
use crate::signal::{
    ProcessLiveness, ProcessSignal, ProcessSignalError, SignalDelivery, SignalKind,
};

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);
const CAPTURE_MAX_BYTES: usize = 1024 * 1024;

pub(crate) struct UnixPtyReaderState {
    in_flight: Arc<AtomicBool>,
    stop_tx: Option<OwnedFd>,
}

pub(crate) struct Platform;

struct UnixPtyReaderLoop {
    reader: Box<dyn Read + Send>,
    poll_fd: OwnedFd,
    stop_rx: OwnedFd,
    pty_tx: mpsc::UnboundedSender<Vec<u8>>,
    wake_tx: mpsc::UnboundedSender<()>,
    in_flight: Arc<AtomicBool>,
    send_delay: Duration,
}

impl UnixPtyReaderLoop {
    fn run(mut self) {
        let mut buf = [0u8; 4096];
        let reader_fd = self.poll_fd.as_raw_fd();
        let stop_fd = self.stop_rx.as_raw_fd();
        loop {
            let mut poll_fds = [
                libc::pollfd {
                    fd: reader_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: stop_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let ready = unsafe { libc::poll(poll_fds.as_mut_ptr(), 2, -1) };
            if ready < 0 {
                if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
            if poll_fds[1].revents != 0
                || (poll_fds[0].revents & (libc::POLLNVAL | libc::POLLERR)) != 0
            {
                break;
            }
            self.in_flight.store(true, Ordering::Release);
            match self.reader.read(&mut buf) {
                Ok(0) => {
                    self.in_flight.store(false, Ordering::Release);
                    break;
                }
                Ok(n) => {
                    if !self.send_delay.is_zero() {
                        std::thread::sleep(self.send_delay);
                    }
                    let sent = self.pty_tx.send(buf[..n].to_vec()).is_ok();
                    self.in_flight.store(false, Ordering::Release);
                    if !sent {
                        break;
                    }
                    let _ = self.wake_tx.send(());
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    self.in_flight.store(false, Ordering::Release);
                }
                Err(_) => {
                    self.in_flight.store(false, Ordering::Release);
                    break;
                }
            }
        }
        drop(self.stop_rx);
        let _ = self.wake_tx.send(());
    }
}

struct ExecutableLookup<'a> {
    command: &'a str,
    cwd: &'a str,
    env: &'a [(String, String)],
}

impl ExecutableLookup<'_> {
    fn is_executable(path: &Path) -> bool {
        if path.is_dir() {
            return false;
        }
        let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        unsafe { libc::access(path.as_ptr(), libc::X_OK) == 0 }
    }

    fn resolve(&self) -> Result<PathBuf, String> {
        let command_path = Path::new(self.command);
        if command_path.is_absolute() || self.command.contains('/') {
            let candidate = if command_path.is_absolute() {
                command_path.to_path_buf()
            } else {
                Path::new(self.cwd).join(command_path)
            };
            return Self::is_executable(&candidate)
                .then_some(candidate)
                .ok_or_else(|| format!("unable to execute command: {}", self.command));
        }

        let path = self
            .env
            .iter()
            .rev()
            .find(|(name, _)| name == "PATH")
            .map(|(_, value)| OsString::from(value))
            .or_else(vmux_path::Executable::system_path_env)
            .ok_or_else(|| format!("unable to resolve command without PATH: {}", self.command))?;
        for path_entry in std::env::split_paths(&path) {
            let candidate = Path::new(self.cwd).join(path_entry).join(command_path);
            if Self::is_executable(&candidate) {
                return Ok(candidate);
            }
        }
        Err(format!("unable to resolve executable: {}", self.command))
    }
}

impl ProcessPlatform for Platform {
    type PtyReaderState = UnixPtyReaderState;

    fn probe_pid(pid: u32) -> ProcessLiveness {
        let Ok(raw_pid) = libc::pid_t::try_from(pid) else {
            return ProcessLiveness::InvalidPid;
        };
        if raw_pid <= 1 {
            return ProcessLiveness::InvalidPid;
        }
        if unsafe { libc::kill(raw_pid, 0) } == 0 {
            return ProcessLiveness::Alive;
        }
        match io::Error::last_os_error().raw_os_error() {
            Some(libc::EPERM) => ProcessLiveness::Alive,
            _ => ProcessLiveness::NotFound,
        }
    }

    fn send_signal(
        pid: u32,
        process_group: bool,
        signal: SignalKind,
    ) -> Result<SignalDelivery, ProcessSignalError> {
        let Ok(raw_pid) = libc::pid_t::try_from(pid) else {
            return Err(ProcessSignalError::InvalidPid(pid));
        };
        if raw_pid <= 1 {
            return Err(ProcessSignalError::InvalidPid(pid));
        }
        let target = if process_group { -raw_pid } else { raw_pid };
        let code = match signal {
            SignalKind::Interrupt => libc::SIGINT,
            SignalKind::Terminate => libc::SIGTERM,
            SignalKind::Kill => libc::SIGKILL,
        };
        if unsafe { libc::kill(target, code) } == 0 {
            return Ok(SignalDelivery::Delivered);
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::ESRCH) => Ok(SignalDelivery::AlreadyExited),
            Some(libc::EPERM) => Err(ProcessSignalError::PermissionDenied { pid, source: error }),
            _ => Err(ProcessSignalError::Failed { pid, source: error }),
        }
    }

    fn kill_process_group(pid: u32) {
        let _ = ProcessSignal::kill_group(pid);
    }

    fn spawn_pty_reader(
        runtime: &TokioHandle,
        _id: ProcessId,
        master: &(dyn MasterPty + Send),
        reader: Box<dyn Read + Send>,
        pty_tx: mpsc::UnboundedSender<Vec<u8>>,
        wake_tx: mpsc::UnboundedSender<()>,
        send_delay: Duration,
    ) -> Result<(Self::PtyReaderState, JoinHandle<()>), String> {
        let reader_fd = master
            .as_raw_fd()
            .ok_or_else(|| "PTY master has no file descriptor".to_string())?;
        let dup_fd = unsafe { libc::fcntl(reader_fd, libc::F_DUPFD_CLOEXEC, 0) };
        if dup_fd < 0 {
            return Err(format!(
                "failed to duplicate PTY reader fd: {}",
                io::Error::last_os_error()
            ));
        }
        let poll_fd = unsafe { OwnedFd::from_raw_fd(dup_fd) };
        let mut fds = [0 as libc::c_int; 2];
        if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
            return Err(format!(
                "failed to create PTY reader stop pipe: {}",
                io::Error::last_os_error()
            ));
        }
        let stop_rx = unsafe { OwnedFd::from_raw_fd(fds[0]) };
        let stop_tx = unsafe { OwnedFd::from_raw_fd(fds[1]) };
        for fd in [stop_rx.as_raw_fd(), stop_tx.as_raw_fd()] {
            if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
                return Err(format!(
                    "failed to configure PTY reader stop pipe: {}",
                    io::Error::last_os_error()
                ));
            }
        }
        let in_flight = Arc::new(AtomicBool::new(false));
        let thread_in_flight = Arc::clone(&in_flight);
        let handle = runtime.spawn_blocking(move || {
            UnixPtyReaderLoop {
                reader,
                poll_fd,
                stop_rx,
                pty_tx,
                wake_tx,
                in_flight: thread_in_flight,
                send_delay,
            }
            .run();
        });
        Ok((
            UnixPtyReaderState {
                in_flight,
                stop_tx: Some(stop_tx),
            },
            handle,
        ))
    }

    fn is_pty_reader_drained(
        master: Option<&(dyn MasterPty + Send)>,
        state: &Self::PtyReaderState,
    ) -> bool {
        if state.in_flight.load(Ordering::Acquire) {
            return false;
        }
        let Some(fd) = master.and_then(|master| master.as_raw_fd()) else {
            return true;
        };
        let mut available: libc::c_int = 0;
        if unsafe { libc::ioctl(fd, libc::FIONREAD as _, &mut available) } < 0 {
            return false;
        }
        available == 0 && !state.in_flight.load(Ordering::Acquire)
    }

    fn drain_pty_reader(
        state: &mut Self::PtyReaderState,
        pty_rx: &mut mpsc::UnboundedReceiver<Vec<u8>>,
        master: &mut Option<Box<dyn MasterPty + Send>>,
        reader_thread: Option<JoinHandle<()>>,
    ) {
        drop(state.stop_tx.take());
        pty_rx.close();
        Self::join_pty_reader(reader_thread);
        drop(master.take());
    }

    fn build_pty_command_base(
        command: &str,
        args: &[String],
        cwd: &str,
        env: &[(String, String)],
    ) -> Result<CommandBuilder, String> {
        if cwd.is_empty() {
            let mut cmd = CommandBuilder::new(command);
            cmd.args(args);
            return Ok(cmd);
        }
        let executable = ExecutableLookup { command, cwd, env }.resolve()?;
        let original_home = env
            .iter()
            .rev()
            .find(|(name, _)| name == "HOME")
            .map(|(_, value)| value.clone())
            .or_else(|| {
                let paths = vmux_profile::ProfilePaths::current();
                if paths.isolated() {
                    Some(paths.tool_home().to_string_lossy().into_owned())
                } else {
                    vmux_path::UserHome::current()
                        .map(|home| home.as_path().to_string_lossy().into_owned())
                }
            });
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.arg("-c");
        cmd.arg(
            "if [ \"$1\" = 1 ]; then export HOME=\"$2\"; else unset HOME; fi; shift 2; exec \"$@\"",
        );
        cmd.arg("vmux-cwd");
        cmd.arg(if original_home.is_some() { "1" } else { "0" });
        cmd.arg(original_home.as_deref().unwrap_or_default());
        cmd.arg(executable);
        cmd.args(args);
        cmd.cwd(cwd);
        Ok(cmd)
    }

    fn finalize_pty_command_env(cmd: &mut CommandBuilder, cwd: &str) {
        if !cwd.is_empty() {
            cmd.env("HOME", cwd);
        }
    }

    fn capture_via_pty(
        shell: &str,
        args: &[String],
        cancel: &vmux_job::CancelToken,
    ) -> Option<Vec<u8>> {
        if cancel.is_canceled() {
            return None;
        }
        let pair = NativePtySystem::default()
            .openpty(PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .ok()?;
        let descriptor = pair.master.as_raw_fd()?;
        let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFL) };
        if flags < 0
            || unsafe { libc::fcntl(descriptor, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
        {
            return None;
        }
        let mut reader = pair.master.try_clone_reader().ok()?;
        let mut command = CommandBuilder::new(shell);
        command.args(args);
        let env = ProcessEnvConfig::from(CurrentProcessEnv);
        for (key, value) in env.vars {
            command.env(key, value);
        }
        command.env("TERM", "xterm-256color");
        if let Some(home) = env.home {
            command.cwd(home);
        }
        let mut child = pair.slave.spawn_command(command).ok()?;
        drop(pair.slave);
        let deadline = Instant::now() + CAPTURE_TIMEOUT;
        let mut bytes = Vec::new();
        let mut buffer = [0; 8192];
        let mut accepted = true;
        loop {
            if cancel.is_canceled() || Instant::now() >= deadline {
                accepted = false;
                break;
            }
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    if bytes.len().saturating_add(count) > CAPTURE_MAX_BYTES {
                        accepted = false;
                        break;
                    }
                    bytes.extend_from_slice(&buffer[..count]);
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) if error.raw_os_error() == Some(libc::EIO) => break,
                Err(_) => {
                    accepted = false;
                    break;
                }
            }
        }
        while accepted && child.try_wait().ok().flatten().is_none() {
            if cancel.is_canceled() || Instant::now() >= deadline {
                accepted = false;
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if !accepted {
            drop(reader);
            drop(pair.master);
            if let Some(id) = child.process_id() {
                let _ = ProcessSignal::kill_group(id);
            }
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        let _ = child.wait();
        drop(reader);
        drop(pair.master);
        Some(bytes)
    }

    fn nu_config_paths(shell: &str, cancel: &vmux_job::CancelToken) -> Option<(String, String)> {
        let mut command = Command::new(shell);
        command.args(["-c", "[$nu.env-path $nu.config-path] | to text"]);
        let options = BoundedProcessOptions::new(CAPTURE_TIMEOUT, 16 * 1024)
            .with_grace(Duration::ZERO)
            .with_capture_stderr(false)
            .with_kill_group_on_exit(false);
        let output = BoundedProcess::run(command, options, cancel.checker()).ok()?;
        if !output.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        Some((lines.next()?.to_string(), lines.next()?.to_string()))
    }

    fn nu_default_config_base(home: &Path) -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            home.join("Library/Application Support")
        }
        #[cfg(not(target_os = "macos"))]
        {
            home.join(".config")
        }
    }
}
