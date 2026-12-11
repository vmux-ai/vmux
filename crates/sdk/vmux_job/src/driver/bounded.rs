use std::fmt;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::process::{ChildStdin, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use super::process_group::{OwnedProcessGroup, OwnedProcessGroupIo};

#[derive(Clone, Debug)]
pub struct BoundedProcessOptions {
    pub timeout: Duration,
    pub max_output_bytes: usize,
    pub combined_limit: bool,
    pub grace: Duration,
    pub drain_timeout: Duration,
    pub stdin: Option<Vec<u8>>,
    pub capture_stderr: bool,
    pub kill_group_on_exit: bool,
}

impl BoundedProcessOptions {
    pub fn new(timeout: Duration, max_output_bytes: usize) -> Self {
        Self {
            timeout,
            max_output_bytes,
            combined_limit: false,
            grace: Duration::from_millis(50),
            drain_timeout: Duration::from_millis(250),
            stdin: None,
            capture_stderr: true,
            kill_group_on_exit: true,
        }
    }

    pub fn with_kill_group_on_exit(mut self, kill_group_on_exit: bool) -> Self {
        self.kill_group_on_exit = kill_group_on_exit;
        self
    }

    pub fn with_combined_limit(mut self, combined: bool) -> Self {
        self.combined_limit = combined;
        self
    }

    pub fn with_grace(mut self, grace: Duration) -> Self {
        self.grace = grace;
        self
    }

    pub fn with_drain_timeout(mut self, drain_timeout: Duration) -> Self {
        self.drain_timeout = drain_timeout;
        self
    }

    pub fn with_stdin(mut self, bytes: Vec<u8>) -> Self {
        self.stdin = Some(bytes);
        self
    }

    pub fn with_capture_stderr(mut self, capture_stderr: bool) -> Self {
        self.capture_stderr = capture_stderr;
        self
    }
}

#[derive(Debug)]
pub struct BoundedOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl BoundedOutput {
    pub fn into_std_output(self) -> Output {
        Output {
            status: self.status,
            stdout: self.stdout,
            stderr: self.stderr,
        }
    }
}

#[derive(Debug)]
pub enum ProcessError {
    Spawn(io::Error),
    Io(io::Error),
    Canceled,
    TimedOut,
    OutputLimitExceeded(usize),
    PipesRemainedOpen,
}

impl fmt::Display for ProcessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn(error) => write!(formatter, "failed to spawn process: {error}"),
            Self::Io(error) => write!(formatter, "process I/O error: {error}"),
            Self::Canceled => formatter.write_str("process execution canceled"),
            Self::TimedOut => formatter.write_str("process execution timed out"),
            Self::OutputLimitExceeded(limit) => {
                write!(formatter, "process output exceeds {limit} bytes")
            }
            Self::PipesRemainedOpen => {
                formatter.write_str("process pipes remained open after child exit")
            }
        }
    }
}

impl std::error::Error for ProcessError {}

pub struct BoundedProcess;

impl BoundedProcess {
    pub fn run_output(
        command: Command,
        timeout: Duration,
        max_output_bytes: usize,
    ) -> Result<BoundedOutput, ProcessError> {
        Self::run(
            command,
            BoundedProcessOptions::new(timeout, max_output_bytes),
            || false,
        )
    }

    pub fn run(
        mut command: Command,
        mut options: BoundedProcessOptions,
        is_canceled: impl Fn() -> bool,
    ) -> Result<BoundedOutput, ProcessError> {
        if is_canceled() {
            return Err(ProcessError::Canceled);
        }
        let stdin_bytes = options.stdin.take();
        command
            .stdin(if stdin_bytes.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(if options.capture_stderr {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        let mut group = OwnedProcessGroup::spawn(&mut command)
            .map_err(ProcessError::Spawn)?
            .with_grace(options.grace);
        let stdout = OwnedProcessGroupIo::child_mut(&mut group)
            .stdout
            .take()
            .ok_or_else(|| ProcessError::Io(io::Error::other("stdout pipe is unavailable")))?;
        let mut stdout = NonBlockingPipe::new(stdout).map_err(ProcessError::Io)?;
        let mut stderr = if options.capture_stderr {
            let pipe = OwnedProcessGroupIo::child_mut(&mut group)
                .stderr
                .take()
                .ok_or_else(|| ProcessError::Io(io::Error::other("stderr pipe is unavailable")))?;
            Some(NonBlockingPipe::new(pipe).map_err(ProcessError::Io)?)
        } else {
            None
        };
        let mut stdin = match (
            OwnedProcessGroupIo::child_mut(&mut group).stdin.take(),
            stdin_bytes,
        ) {
            (Some(stdin), Some(bytes)) => {
                Self::set_nonblocking(stdin.as_raw_fd()).map_err(ProcessError::Io)?;
                Some(StdinWriter {
                    stream: stdin,
                    bytes,
                    offset: 0,
                })
            }
            _ => None,
        };
        let mut stdin_error = None;
        let status = Self::pump(
            &mut group,
            &mut stdout,
            stderr.as_mut(),
            &mut stdin,
            &mut stdin_error,
            &options,
            &is_canceled,
        )?;
        if let Some(error) = stdin_error
            && (status.success() || error.kind() != io::ErrorKind::BrokenPipe)
        {
            return Err(ProcessError::Io(error));
        }
        Ok(BoundedOutput {
            status,
            stdout: stdout.bytes,
            stderr: stderr.map(|pipe| pipe.bytes).unwrap_or_default(),
        })
    }

    fn pump_stdin(stdin: &mut Option<StdinWriter>, stdin_error: &mut Option<io::Error>) {
        let Some(writer) = stdin.as_mut() else {
            return;
        };
        while writer.offset < writer.bytes.len() {
            match writer.stream.write(&writer.bytes[writer.offset..]) {
                Ok(0) => {
                    *stdin_error = Some(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "failed to write child stdin",
                    ));
                    *stdin = None;
                    return;
                }
                Ok(count) => writer.offset += count,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    return;
                }
                Err(error) => {
                    *stdin_error = Some(error);
                    *stdin = None;
                    return;
                }
            }
        }
        *stdin = None;
    }

    #[allow(clippy::too_many_arguments)]
    fn pump<R1: Read + AsRawFd, R2: Read + AsRawFd>(
        group: &mut OwnedProcessGroup,
        stdout: &mut NonBlockingPipe<R1>,
        mut stderr: Option<&mut NonBlockingPipe<R2>>,
        stdin: &mut Option<StdinWriter>,
        stdin_error: &mut Option<io::Error>,
        options: &BoundedProcessOptions,
        is_canceled: &impl Fn() -> bool,
    ) -> Result<ExitStatus, ProcessError> {
        let deadline = Instant::now().checked_add(options.timeout);
        let (mut status, mut drain_deadline, mut total_used) = (None, None, 0usize);
        let mut drain_armed = false;
        loop {
            if is_canceled() {
                let _ = OwnedProcessGroupIo::terminate_then_kill(group, options.grace);
                return Err(ProcessError::Canceled);
            }
            let now = Instant::now();
            if deadline.is_some_and(|limit| now >= limit) {
                let _ = OwnedProcessGroupIo::terminate_then_kill(group, options.grace);
                return Err(ProcessError::TimedOut);
            }
            Self::pump_stdin(stdin, stdin_error);
            let read_result = Self::drain_pipe(
                stdout,
                &mut total_used,
                options.max_output_bytes,
                options.combined_limit,
            )
            .and_then(|()| match stderr.as_deref_mut() {
                Some(pipe) => Self::drain_pipe(
                    pipe,
                    &mut total_used,
                    options.max_output_bytes,
                    options.combined_limit,
                ),
                None => Ok(()),
            });
            if let Err(error) = read_result {
                let _ = OwnedProcessGroupIo::terminate_then_kill(group, options.grace);
                return Err(error);
            }
            if status.is_none() {
                status = OwnedProcessGroupIo::try_wait(group).map_err(ProcessError::Io)?;
            }
            let drained = stdout.closed && stderr.as_deref().is_none_or(|pipe| pipe.closed);
            if let Some(exit_status) = status {
                if options.kill_group_on_exit && !drain_armed {
                    group.kill_group();
                    drain_deadline = Instant::now().checked_add(options.drain_timeout);
                    drain_armed = true;
                    if !drained {
                        continue;
                    }
                }
                if drained {
                    return Ok(exit_status);
                }
                if options.kill_group_on_exit {
                    let wait = match drain_deadline {
                        Some(limit) if now >= limit => {
                            return Err(ProcessError::PipesRemainedOpen);
                        }
                        Some(limit) => limit
                            .saturating_duration_since(now)
                            .min(Duration::from_millis(5)),
                        None => Duration::from_millis(5),
                    };
                    Self::wait_pipes(stdout, stderr.as_deref(), stdin.as_ref(), wait);
                    continue;
                }
            }
            let wait = deadline.map_or(Duration::from_millis(10), |limit| {
                limit
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(10))
            });
            Self::wait_pipes(stdout, stderr.as_deref(), stdin.as_ref(), wait);
        }
    }

    fn wait_pipes<R1: AsRawFd, R2: AsRawFd>(
        stdout: &NonBlockingPipe<R1>,
        stderr: Option<&NonBlockingPipe<R2>>,
        stdin: Option<&StdinWriter>,
        timeout: Duration,
    ) {
        let mut fds = [
            libc::pollfd {
                fd: -1,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: -1,
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: -1,
                events: libc::POLLOUT,
                revents: 0,
            },
        ];
        let mut count = 0usize;
        if !stdout.closed {
            fds[count] = libc::pollfd {
                fd: stdout.stream.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            count += 1;
        }
        if let Some(pipe) = stderr
            && !pipe.closed
        {
            fds[count] = libc::pollfd {
                fd: pipe.stream.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            count += 1;
        }
        if let Some(writer) = stdin {
            fds[count] = libc::pollfd {
                fd: writer.stream.as_raw_fd(),
                events: libc::POLLOUT,
                revents: 0,
            };
            count += 1;
        }
        if count == 0 {
            std::thread::sleep(timeout.min(Duration::from_millis(1)));
            return;
        }
        let wait_ms = timeout.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        unsafe {
            libc::poll(fds.as_mut_ptr(), count as libc::nfds_t, wait_ms);
        }
    }

    fn set_nonblocking(fd: libc::c_int) -> io::Result<()> {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn drain_pipe<R: Read + AsRawFd>(
        pipe: &mut NonBlockingPipe<R>,
        total_used: &mut usize,
        limit: usize,
        combined: bool,
    ) -> Result<(), ProcessError> {
        if pipe.closed {
            return Ok(());
        }
        let mut buffer = [0u8; 65536];
        loop {
            let count = match pipe.stream.read(&mut buffer) {
                Ok(0) => {
                    pipe.closed = true;
                    return Ok(());
                }
                Ok(count) => count,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    return Ok(());
                }
                Err(error) => return Err(ProcessError::Io(error)),
            };
            let used = if combined {
                total_used.saturating_add(count)
            } else {
                pipe.bytes.len().saturating_add(count)
            };
            if used > limit {
                return Err(ProcessError::OutputLimitExceeded(limit));
            }
            *total_used = total_used.saturating_add(count);
            pipe.bytes.extend_from_slice(&buffer[..count]);
        }
    }
}

struct StdinWriter {
    stream: ChildStdin,
    bytes: Vec<u8>,
    offset: usize,
}

struct NonBlockingPipe<R> {
    stream: R,
    bytes: Vec<u8>,
    closed: bool,
}

impl<R: Read + AsRawFd> NonBlockingPipe<R> {
    fn new(stream: R) -> io::Result<Self> {
        BoundedProcess::set_nonblocking(stream.as_raw_fd())?;
        Ok(Self {
            stream,
            bytes: Vec::new(),
            closed: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn captures_stdout_stderr_and_stdin() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "cat; echo err-msg >&2"]);
        let options = BoundedProcessOptions::new(Duration::from_secs(5), 4096)
            .with_stdin(b"hello-stdin".to_vec());
        let output = BoundedProcess::run(command, options, || false).unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"hello-stdin");
        assert_eq!(output.stderr, b"err-msg\n");

        let mut quick = Command::new("/bin/sh");
        quick.args(["-c", "printf 'bounded-ok'"]);
        let quick_out = BoundedProcess::run_output(quick, Duration::from_secs(5), 1024).unwrap();
        assert!(quick_out.status.success());
        assert_eq!(quick_out.stdout, b"bounded-ok");
    }

    #[test]
    fn enforces_output_limit_and_timeout_and_cancellation() {
        let mut big = Command::new("/bin/sh");
        big.args(["-c", "head -c 2048 /dev/zero"]);
        let error = BoundedProcess::run(
            big,
            BoundedProcessOptions::new(Duration::from_secs(5), 512),
            || false,
        )
        .unwrap_err();
        assert!(matches!(error, ProcessError::OutputLimitExceeded(512)));

        let mut slow = Command::new("/bin/sleep");
        slow.arg("10");
        let error = BoundedProcess::run(
            slow,
            BoundedProcessOptions::new(Duration::from_millis(80), 512)
                .with_grace(Duration::from_millis(20)),
            || false,
        )
        .unwrap_err();
        assert!(matches!(error, ProcessError::TimedOut));

        let canceled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&canceled);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            flag.store(true, Ordering::Release);
        });
        let mut wait = Command::new("/bin/sleep");
        wait.arg("10");
        let error = BoundedProcess::run(
            wait,
            BoundedProcessOptions::new(Duration::from_secs(5), 512)
                .with_grace(Duration::from_millis(20)),
            || canceled.load(Ordering::Acquire),
        )
        .unwrap_err();
        assert!(matches!(error, ProcessError::Canceled));
    }

    #[test]
    fn kills_background_grandchild_even_when_pipes_drain_immediately() {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "sleep 30 >/dev/null 2>&1 & printf '%s' \"$!\"; exit 0",
        ]);
        let options = BoundedProcessOptions::new(Duration::from_secs(5), 4096);
        let output = BoundedProcess::run(command, options, || false).unwrap();
        assert!(output.status.success());
        let pid: i32 = String::from_utf8(output.stdout)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while unsafe { libc::kill(pid, 0) } == 0 {
            assert!(
                Instant::now() < deadline,
                "background grandchild {pid} leaked after exit"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn max_timeout_and_zero_drain_timeout_do_not_panic_or_skip_post_exit_drain() {
        let mut max_cmd = Command::new("/bin/sh");
        max_cmd.args(["-c", "printf 'ok'"]);
        let max_out = BoundedProcess::run(
            max_cmd,
            BoundedProcessOptions::new(Duration::MAX, 4096).with_drain_timeout(Duration::MAX),
            || false,
        )
        .unwrap();
        assert_eq!(max_out.stdout, b"ok");

        let mut zero_drain = Command::new("/bin/sh");
        zero_drain.args(["-c", "printf 'done'"]);
        let zero_out = BoundedProcess::run(
            zero_drain,
            BoundedProcessOptions::new(Duration::from_secs(5), 4096)
                .with_drain_timeout(Duration::ZERO),
            || false,
        )
        .unwrap();
        assert_eq!(zero_out.stdout, b"done");
    }
}
