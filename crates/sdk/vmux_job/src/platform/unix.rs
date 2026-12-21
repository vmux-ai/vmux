use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, ChildStdin, Command, ExitStatus, Output, Stdio};
use std::time::{Duration, Instant};

use super::handle::{BoundedProcessOptions, ProcessError, Reaper};

#[cfg(test)]
mod tests;

pub struct Descriptors;

impl Descriptors {
    pub fn isolate(command: &mut Command) -> io::Result<()> {
        let limit = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
        let fallback_limit = if limit < 0 {
            65_536
        } else {
            limit.min(65_536) as i32
        };
        unsafe {
            command.pre_exec(move || {
                #[cfg(target_os = "linux")]
                {
                    const CLOSE_RANGE_CLOEXEC: libc::c_uint = 1 << 2;
                    if libc::syscall(
                        libc::SYS_close_range,
                        3 as libc::c_uint,
                        libc::c_uint::MAX,
                        CLOSE_RANGE_CLOEXEC,
                    ) == 0
                    {
                        return Ok(());
                    }
                }
                for descriptor in 3..fallback_limit {
                    let flags = libc::fcntl(descriptor, libc::F_GETFD);
                    if flags >= 0
                        && libc::fcntl(descriptor, libc::F_SETFD, flags | libc::FD_CLOEXEC) < 0
                    {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        Ok(())
    }
}

pub struct ProcessGroup(libc::pid_t);

impl ProcessGroup {
    pub fn of(pid: u32) -> io::Result<Self> {
        let pid = libc::pid_t::try_from(pid).map_err(|_| io::Error::other("invalid child PID"))?;
        if pid <= 1 {
            return Err(io::Error::other("invalid child PID"));
        }
        Ok(Self(pid))
    }

    pub fn alive(pid: i32) -> bool {
        pid > 0 && unsafe { libc::kill(pid as libc::pid_t, 0) } == 0
    }

    pub fn kill_pid(pid: u32) {
        if let Ok(group) = Self::of(pid) {
            let _ = group.kill();
        }
    }

    pub fn terminate(&self) -> io::Result<()> {
        self.signal(libc::SIGTERM)
    }

    pub fn kill(&self) -> io::Result<()> {
        self.signal(libc::SIGKILL)
    }

    pub fn terminate_then_kill(child: &mut Child, grace: Duration) -> io::Result<ExitStatus> {
        let group = Self::of(child.id()).ok();
        let kill_group = || {
            if let Some(group) = &group {
                let _ = group.kill();
            }
        };
        if let Some(status) = child.try_wait()? {
            kill_group();
            return Ok(status);
        }
        if !grace.is_zero() {
            if let Some(group) = &group {
                let _ = group.terminate();
            }
            let deadline = Instant::now().checked_add(grace.min(Duration::from_secs(3600)));
            while deadline.is_some_and(|limit| Instant::now() < limit) {
                if let Some(status) = child.try_wait()? {
                    kill_group();
                    return Ok(status);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        kill_group();
        let _ = child.kill();
        child.wait()
    }

    fn signal(&self, signal: i32) -> io::Result<()> {
        if unsafe { libc::kill(-self.0, signal) } == 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        Err(error)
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

pub struct OwnedProcessGroup {
    child: Option<Child>,
    reaped: bool,
    grace: Duration,
}

impl OwnedProcessGroup {
    pub fn spawn(command: &mut Command) -> io::Result<Self> {
        command.process_group(0);
        let child = command.spawn()?;
        Ok(Self::from_child(child))
    }

    pub fn from_child(child: Child) -> Self {
        Self {
            child: Some(child),
            reaped: false,
            grace: Duration::from_millis(50),
        }
    }

    pub fn with_grace(mut self, grace: Duration) -> Self {
        self.grace = grace;
        self
    }

    pub fn id(&self) -> u32 {
        self.child.as_ref().map_or(0, Child::id)
    }

    pub fn kill_group(&self) {
        if let Some(child) = &self.child {
            ProcessGroup::kill_pid(child.id());
        }
    }

    pub fn into_reaper(mut self) -> io::Result<()> {
        self.reaped = true;
        match self.child.take() {
            Some(child) => Reaper::start(child),
            None => Ok(()),
        }
    }
}

impl Drop for OwnedProcessGroup {
    fn drop(&mut self) {
        if !self.reaped {
            OwnedProcessGroupIo::kill_and_reap(self);
        }
    }
}

pub struct OwnedProcessGroupIo;

impl OwnedProcessGroupIo {
    pub fn child_mut(group: &mut OwnedProcessGroup) -> &mut Child {
        group.child.as_mut().expect("owned child already taken")
    }

    pub fn try_wait(group: &mut OwnedProcessGroup) -> io::Result<Option<ExitStatus>> {
        if group.reaped {
            return Ok(None);
        }
        let Some(child) = group.child.as_mut() else {
            return Ok(None);
        };
        let status = child.try_wait()?;
        if status.is_some() {
            group.reaped = true;
        }
        Ok(status)
    }

    pub fn wait(group: &mut OwnedProcessGroup) -> io::Result<ExitStatus> {
        let status = Self::child_mut(group).wait()?;
        group.reaped = true;
        Ok(status)
    }

    pub fn terminate_then_kill(
        group: &mut OwnedProcessGroup,
        grace: Duration,
    ) -> io::Result<ExitStatus> {
        let status = ProcessGroup::terminate_then_kill(Self::child_mut(group), grace)?;
        group.reaped = true;
        Ok(status)
    }

    pub fn kill_and_reap(group: &mut OwnedProcessGroup) {
        if group.child.is_some() {
            let _ = Self::terminate_then_kill(group, group.grace);
        }
    }
}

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
        let stdio = |piped| if piped { Stdio::piped() } else { Stdio::null() };
        command
            .stdin(stdio(stdin_bytes.is_some()))
            .stdout(Stdio::piped())
            .stderr(stdio(options.capture_stderr));
        let mut group = OwnedProcessGroup::spawn(&mut command)
            .map_err(ProcessError::Spawn)?
            .with_grace(options.grace);
        let child = OwnedProcessGroupIo::child_mut(&mut group);
        let stdout_pipe = child
            .stdout
            .take()
            .ok_or_else(|| ProcessError::Io(io::Error::other("stdout pipe is unavailable")))?;
        let stderr_pipe =
            if options.capture_stderr {
                Some(child.stderr.take().ok_or_else(|| {
                    ProcessError::Io(io::Error::other("stderr pipe is unavailable"))
                })?)
            } else {
                None
            };
        let stdin_pipe = child.stdin.take();
        let mut stdout = NonBlockingPipe::new(stdout_pipe).map_err(ProcessError::Io)?;
        let mut stderr = stderr_pipe
            .map(NonBlockingPipe::new)
            .transpose()
            .map_err(ProcessError::Io)?;
        let mut stdin = match (stdin_pipe, stdin_bytes) {
            (Some(stream), Some(bytes)) => {
                Self::set_nonblocking(stream.as_raw_fd()).map_err(ProcessError::Io)?;
                Some(StdinWriter {
                    stream,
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
            let read_result = Self::drain_pipe(stdout, &mut total_used, options).and_then(|()| {
                match stderr.as_deref_mut() {
                    Some(pipe) => Self::drain_pipe(pipe, &mut total_used, options),
                    None => Ok(()),
                }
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
        let mut fds = [libc::pollfd {
            fd: -1,
            events: 0,
            revents: 0,
        }; 3];
        let mut count = 0usize;
        if !stdout.closed {
            (fds[count].fd, fds[count].events) = (stdout.stream.as_raw_fd(), libc::POLLIN);
            count += 1;
        }
        if let Some(pipe) = stderr
            && !pipe.closed
        {
            (fds[count].fd, fds[count].events) = (pipe.stream.as_raw_fd(), libc::POLLIN);
            count += 1;
        }
        if let Some(writer) = stdin {
            (fds[count].fd, fds[count].events) = (writer.stream.as_raw_fd(), libc::POLLOUT);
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
        options: &BoundedProcessOptions,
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
            let used = if options.combined_limit {
                total_used.saturating_add(count)
            } else {
                pipe.bytes.len().saturating_add(count)
            };
            if used > options.max_output_bytes {
                return Err(ProcessError::OutputLimitExceeded(options.max_output_bytes));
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
