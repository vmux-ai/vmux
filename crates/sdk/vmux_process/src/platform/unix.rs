use std::env;
use std::ffi::{CString, OsString};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

use libc::pid_t;
use portable_pty::{CommandBuilder, MasterPty, NativePtySystem, PtySize, PtySystem};
use tokio::sync::mpsc;
use vmux_job::CancelToken;
use vmux_job::process::{BoundedProcess, BoundedProcessOptions};
use vmux_path::{SystemPathEnv, UserHome};
use vmux_profile::Paths;

use super::{
    CapturedPtyOutput, DrainedPtyReader, FinalizedPtyCommandEnv, JoinedPtyReader, NuConfigPaths,
    NuDefaultConfigBase, PidLivenessProbe, ProcessGroupKilled, PtyCommandBase, PtyCommandRequest,
    PtyReaderDrainRequest, PtyReaderDrained, PtyReaderSpawnRequest, SentProcessSignal,
    SpawnedPtyReader,
};
use crate::login_shell::{CurrentProcessEnv, ProcessEnvConfig};
use crate::signal::{Liveness, ProcessSignalError, SignalDelivery, SignalKind};

const CAPTURE_TIMEOUT: Duration = Duration::from_secs(10);
const CAPTURE_MAX_BYTES: usize = 1024 * 1024;

pub(crate) struct UnixPtyReaderState {
    in_flight: Arc<AtomicBool>,
    stop_tx: Option<OwnedFd>,
}

struct UnixPtyReaderLoop {
    reader: Box<dyn Read + Send>,
    poll_fd: OwnedFd,
    stop_rx: OwnedFd,
    pty_tx: mpsc::UnboundedSender<Vec<u8>>,
    wake_tx: mpsc::UnboundedSender<()>,
    in_flight: Arc<AtomicBool>,
    send_delay: Duration,
}

impl From<UnixPtyReaderLoop> for DrainedPtyReader {
    fn from(mut reader_loop: UnixPtyReaderLoop) -> Self {
        let mut buf = [0u8; 4096];
        let reader_fd = reader_loop.poll_fd.as_raw_fd();
        let stop_fd = reader_loop.stop_rx.as_raw_fd();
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
            reader_loop.in_flight.store(true, Ordering::Release);
            match reader_loop.reader.read(&mut buf) {
                Ok(0) => {
                    reader_loop.in_flight.store(false, Ordering::Release);
                    break;
                }
                Ok(n) => {
                    if !reader_loop.send_delay.is_zero() {
                        thread::sleep(reader_loop.send_delay);
                    }
                    let sent = reader_loop.pty_tx.send(buf[..n].to_vec()).is_ok();
                    reader_loop.in_flight.store(false, Ordering::Release);
                    if !sent {
                        break;
                    }
                    let _ = reader_loop.wake_tx.send(());
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {
                    reader_loop.in_flight.store(false, Ordering::Release);
                }
                Err(_) => {
                    reader_loop.in_flight.store(false, Ordering::Release);
                    break;
                }
            }
        }
        drop(reader_loop.stop_rx);
        let _ = reader_loop.wake_tx.send(());
        Self(())
    }
}

impl From<u32> for PidLivenessProbe {
    fn from(pid: u32) -> Self {
        let Ok(raw_pid) = pid_t::try_from(pid) else {
            return Self(Liveness::InvalidPid);
        };
        if raw_pid <= 1 {
            return Self(Liveness::InvalidPid);
        }
        if unsafe { libc::kill(raw_pid, 0) } == 0 {
            return Self(Liveness::Alive);
        }
        let liveness = match io::Error::last_os_error().raw_os_error() {
            Some(libc::EPERM) => Liveness::Alive,
            _ => Liveness::NotFound,
        };
        Self(liveness)
    }
}

impl TryFrom<(u32, bool, SignalKind)> for SentProcessSignal {
    type Error = ProcessSignalError;

    fn try_from(
        (pid, process_group, signal): (u32, bool, SignalKind),
    ) -> Result<Self, Self::Error> {
        let Ok(raw_pid) = pid_t::try_from(pid) else {
            return Err(ProcessSignalError::InvalidPid(pid));
        };
        if raw_pid <= 1 {
            return Err(ProcessSignalError::InvalidPid(pid));
        }
        let target = if process_group { -raw_pid } else { raw_pid };
        let code = match signal {
            SignalKind::Terminate => libc::SIGTERM,
            SignalKind::Kill => libc::SIGKILL,
        };
        if unsafe { libc::kill(target, code) } == 0 {
            return Ok(Self(SignalDelivery::Delivered));
        }
        let error = io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::ESRCH) => Ok(Self(SignalDelivery::AlreadyExited)),
            Some(libc::EPERM) => Err(ProcessSignalError::PermissionDenied { pid, source: error }),
            _ => Err(ProcessSignalError::Failed { pid, source: error }),
        }
    }
}

impl From<u32> for ProcessGroupKilled {
    fn from(pid: u32) -> Self {
        let _ = SentProcessSignal::try_from((pid, true, SignalKind::Kill));
        Self(())
    }
}

impl TryFrom<PtyReaderSpawnRequest<'_>> for SpawnedPtyReader {
    type Error = String;

    fn try_from(request: PtyReaderSpawnRequest<'_>) -> Result<Self, Self::Error> {
        let reader_fd = request
            .master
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
        let reader = request.reader;
        let pty_tx = request.pty_tx;
        let wake_tx = request.wake_tx;
        let send_delay = request.send_delay;
        let handle = request.runtime.spawn_blocking(move || {
            let _ = DrainedPtyReader::from(UnixPtyReaderLoop {
                reader,
                poll_fd,
                stop_rx,
                pty_tx,
                wake_tx,
                in_flight: thread_in_flight,
                send_delay,
            });
        });
        Ok(Self((
            UnixPtyReaderState {
                in_flight,
                stop_tx: Some(stop_tx),
            },
            handle,
        )))
    }
}

impl From<(Option<&(dyn MasterPty + Send)>, &UnixPtyReaderState)> for PtyReaderDrained {
    fn from((master, state): (Option<&(dyn MasterPty + Send)>, &UnixPtyReaderState)) -> Self {
        if state.in_flight.load(Ordering::Acquire) {
            return Self(false);
        }
        let Some(fd) = master.and_then(|master| master.as_raw_fd()) else {
            return Self(true);
        };
        let mut available: libc::c_int = 0;
        if unsafe { libc::ioctl(fd, libc::FIONREAD as _, &mut available) } < 0 {
            return Self(false);
        }
        Self(available == 0 && !state.in_flight.load(Ordering::Acquire))
    }
}

impl From<PtyReaderDrainRequest<'_>> for DrainedPtyReader {
    fn from(request: PtyReaderDrainRequest<'_>) -> Self {
        drop(request.state.stop_tx.take());
        request.pty_rx.close();
        let _ = JoinedPtyReader::from(request.reader_thread);
        drop(request.master.take());
        Self(())
    }
}

impl TryFrom<&PtyCommandRequest<'_>> for PtyCommandBase {
    type Error = String;

    fn try_from(request: &PtyCommandRequest<'_>) -> Result<Self, Self::Error> {
        if request.cwd.is_empty() {
            let mut cmd = CommandBuilder::new(request.command);
            cmd.args(request.args);
            return Ok(Self(cmd));
        }
        let command_path = Path::new(request.command);
        let executable = if command_path.is_absolute() || request.command.contains('/') {
            let candidate = if command_path.is_absolute() {
                command_path.to_path_buf()
            } else {
                Path::new(request.cwd).join(command_path)
            };
            let is_executable = !candidate.is_dir()
                && CString::new(candidate.as_os_str().as_bytes())
                    .is_ok_and(|raw| unsafe { libc::access(raw.as_ptr(), libc::X_OK) == 0 });
            if !is_executable {
                return Err(format!("unable to execute command: {}", request.command));
            }
            candidate
        } else {
            let path = request
                .env
                .iter()
                .rev()
                .find(|(name, _)| name == "PATH")
                .map(|(_, value)| OsString::from(value))
                .or_else(|| Option::<OsString>::from(SystemPathEnv))
                .ok_or_else(|| {
                    format!(
                        "unable to resolve command without PATH: {}",
                        request.command
                    )
                })?;
            let mut resolved = None;
            for path_entry in env::split_paths(&path) {
                let candidate = Path::new(request.cwd).join(path_entry).join(command_path);
                if !candidate.is_dir()
                    && CString::new(candidate.as_os_str().as_bytes())
                        .is_ok_and(|raw| unsafe { libc::access(raw.as_ptr(), libc::X_OK) == 0 })
                {
                    resolved = Some(candidate);
                    break;
                }
            }
            resolved.ok_or_else(|| format!("unable to resolve executable: {}", request.command))?
        };
        let original_home = request
            .env
            .iter()
            .rev()
            .find(|(name, _)| name == "HOME")
            .map(|(_, value)| value.clone())
            .or_else(|| {
                let paths = Paths::from(());
                if vmux_profile::PathsIsolated::from(&paths).0 {
                    Some(
                        vmux_profile::ToolHome::from(&paths)
                            .0
                            .to_string_lossy()
                            .into_owned(),
                    )
                } else {
                    UserHome::try_from(())
                        .ok()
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
        cmd.args(request.args);
        cmd.cwd(request.cwd);
        Ok(Self(cmd))
    }
}

impl From<(&mut CommandBuilder, &str)> for FinalizedPtyCommandEnv {
    fn from((cmd, cwd): (&mut CommandBuilder, &str)) -> Self {
        if !cwd.is_empty() {
            cmd.env("HOME", cwd);
        }
        Self(())
    }
}

impl From<(&str, &[String], &CancelToken)> for CapturedPtyOutput {
    fn from((shell, args, cancel): (&str, &[String], &CancelToken)) -> Self {
        if bool::from(cancel) {
            return Self(None);
        }
        let Ok(pair) = NativePtySystem::default().openpty(PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        }) else {
            return Self(None);
        };
        let Some(descriptor) = pair.master.as_raw_fd() else {
            return Self(None);
        };
        let flags = unsafe { libc::fcntl(descriptor, libc::F_GETFL) };
        if flags < 0
            || unsafe { libc::fcntl(descriptor, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
        {
            return Self(None);
        }
        let Ok(mut reader) = pair.master.try_clone_reader() else {
            return Self(None);
        };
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
        let Ok(mut child) = pair.slave.spawn_command(command) else {
            return Self(None);
        };
        drop(pair.slave);
        let deadline = Instant::now() + CAPTURE_TIMEOUT;
        let mut bytes = Vec::new();
        let mut buffer = [0; 8192];
        let mut accepted = true;
        loop {
            if bool::from(cancel) || Instant::now() >= deadline {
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
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) if error.raw_os_error() == Some(libc::EIO) => break,
                Err(_) => {
                    accepted = false;
                    break;
                }
            }
        }
        while accepted && child.try_wait().ok().flatten().is_none() {
            if bool::from(cancel) || Instant::now() >= deadline {
                accepted = false;
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        if !accepted {
            drop(reader);
            drop(pair.master);
            if let Some(id) = child.process_id() {
                let _ = SentProcessSignal::try_from((id, true, SignalKind::Kill));
            }
            let _ = child.kill();
            let _ = child.wait();
            return Self(None);
        }
        let _ = child.wait();
        drop(reader);
        drop(pair.master);
        Self(Some(bytes))
    }
}

impl From<(&str, &CancelToken)> for NuConfigPaths {
    fn from((shell, cancel): (&str, &CancelToken)) -> Self {
        let mut command = Command::new(shell);
        command.args(["-c", "[$nu.env-path $nu.config-path] | to text"]);
        let options = BoundedProcessOptions {
            grace: Duration::ZERO,
            capture_stderr: false,
            kill_group_on_exit: false,
            ..BoundedProcessOptions::from((CAPTURE_TIMEOUT, 16 * 1024))
        };
        let cancel_check = cancel.clone();
        let Ok(BoundedProcess(output)) =
            BoundedProcess::try_from((command, options, move || bool::from(&cancel_check)))
        else {
            return Self(None);
        };
        if !output.status.success() {
            return Self(None);
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let (Some(env_path), Some(config_path)) = (lines.next(), lines.next()) else {
            return Self(None);
        };
        Self(Some((env_path.to_string(), config_path.to_string())))
    }
}

impl From<&Path> for NuDefaultConfigBase {
    fn from(home: &Path) -> Self {
        #[cfg(target_os = "macos")]
        {
            Self(home.join("Library/Application Support"))
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self(home.join(".config"))
        }
    }
}
