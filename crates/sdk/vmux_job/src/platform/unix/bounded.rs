use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::thread;
use std::time::Duration;

use super::{BoundedOutput, Deadline, OwnedProcessGroup, OwnedProcessGroupIo, ProcessGroup};
use crate::handle::{BoundedProcessOptions, ProcessError};

pub(super) struct BoundedRunner {
    group: OwnedProcessGroup,
    stdout: NonBlockingPipe<ChildStdout>,
    stderr: Option<NonBlockingPipe<ChildStderr>>,
    stdin: Option<StdinWriter>,
    stdin_error: Option<io::Error>,
    options: BoundedProcessOptions,
}

impl TryFrom<(Command, BoundedProcessOptions)> for BoundedRunner {
    type Error = ProcessError;

    fn try_from(
        (mut command, mut options): (Command, BoundedProcessOptions),
    ) -> Result<Self, Self::Error> {
        let stdin_bytes = options.stdin.take();
        let stdio = |piped| if piped { Stdio::piped() } else { Stdio::null() };
        command
            .stdin(stdio(stdin_bytes.is_some()))
            .stdout(Stdio::piped())
            .stderr(stdio(options.capture_stderr));
        let mut group =
            OwnedProcessGroup::new(&mut command, options.grace).map_err(ProcessError::Spawn)?;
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
        let stdout = NonBlockingPipe::new(stdout_pipe).map_err(ProcessError::Io)?;
        let stderr = stderr_pipe
            .map(NonBlockingPipe::new)
            .transpose()
            .map_err(ProcessError::Io)?;
        let stdin = match (stdin_pipe, stdin_bytes) {
            (Some(stream), Some(bytes)) => {
                Some(StdinWriter::new(stream, bytes).map_err(ProcessError::Io)?)
            }
            _ => None,
        };
        Ok(Self {
            group,
            stdout,
            stderr,
            stdin,
            stdin_error: None,
            options,
        })
    }
}

impl BoundedRunner {
    pub(super) fn run(
        mut self,
        is_canceled: impl Fn() -> bool,
    ) -> Result<BoundedOutput, ProcessError> {
        let status = self.pump(&is_canceled)?;
        if let Some(error) = self.stdin_error
            && (status.success() || error.kind() != io::ErrorKind::BrokenPipe)
        {
            return Err(ProcessError::Io(error));
        }
        Ok(BoundedOutput {
            status,
            stdout: self.stdout.bytes,
            stderr: self.stderr.map(|pipe| pipe.bytes).unwrap_or_default(),
        })
    }

    fn pump(&mut self, is_canceled: &impl Fn() -> bool) -> Result<ExitStatus, ProcessError> {
        let deadline = Deadline::after(self.options.timeout);
        let (mut status, mut drain_deadline, mut total_used) = (None, None, 0usize);
        loop {
            if is_canceled() {
                OwnedProcessGroupIo::kill_and_reap(&mut self.group);
                return Err(ProcessError::Canceled);
            }
            if deadline.reached() {
                OwnedProcessGroupIo::kill_and_reap(&mut self.group);
                return Err(ProcessError::TimedOut);
            }
            if let Some(writer) = self.stdin.as_mut() {
                match writer.pump() {
                    Ok(true) => self.stdin = None,
                    Ok(false) => {}
                    Err(error) => {
                        self.stdin_error = Some(error);
                        self.stdin = None;
                    }
                }
            }
            let read_result = self
                .stdout
                .drain(&mut total_used, &self.options)
                .and_then(|()| match self.stderr.as_mut() {
                    Some(pipe) => pipe.drain(&mut total_used, &self.options),
                    None => Ok(()),
                });
            if let Err(error) = read_result {
                OwnedProcessGroupIo::kill_and_reap(&mut self.group);
                return Err(error);
            }
            if status.is_none() {
                status = self.try_wait_group().map_err(ProcessError::Io)?;
            }
            let drained = self.stdout.closed && self.stderr.as_ref().is_none_or(|pipe| pipe.closed);
            if let Some(exit_status) = status {
                if self.options.kill_group_on_exit && drain_deadline.is_none() {
                    if let Some(child) = &self.group.child.child {
                        ProcessGroup::kill_pid(child.id());
                        self.group.child.group_cleaned = true;
                    }
                    drain_deadline = Some(Deadline::after(self.options.drain_timeout));
                    if !drained {
                        continue;
                    }
                }
                if drained {
                    return Ok(exit_status);
                }
                if let Some(limit) = &drain_deadline {
                    if limit.reached() {
                        return Err(ProcessError::PipesRemainedOpen);
                    }
                    PipeFds::from_pipes(&self.stdout, self.stderr.as_ref(), self.stdin.as_ref())
                        .wait(limit.remaining(Duration::from_millis(5)));
                    continue;
                }
            }
            PipeFds::from_pipes(&self.stdout, self.stderr.as_ref(), self.stdin.as_ref())
                .wait(deadline.remaining(Duration::from_millis(10)));
        }
    }

    fn try_wait_group(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.group.child.reaped {
            return Ok(None);
        }
        let Some(child) = self.group.child.child.as_mut() else {
            return Ok(None);
        };
        let status = child.try_wait()?;
        if status.is_some() {
            self.group.child.reaped = true;
        }
        Ok(status)
    }
}

struct NonBlockingFd(RawFd);

impl NonBlockingFd {
    fn enable(self) -> io::Result<()> {
        let flags = unsafe { libc::fcntl(self.0, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(self.0, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

struct StdinWriter {
    stream: ChildStdin,
    bytes: Vec<u8>,
    offset: usize,
}

impl StdinWriter {
    fn new(stream: ChildStdin, bytes: Vec<u8>) -> io::Result<Self> {
        NonBlockingFd(stream.as_raw_fd()).enable()?;
        Ok(Self {
            stream,
            bytes,
            offset: 0,
        })
    }

    fn pump(&mut self) -> Result<bool, io::Error> {
        while self.offset < self.bytes.len() {
            match self.stream.write(&self.bytes[self.offset..]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "failed to write child stdin",
                    ));
                }
                Ok(count) => self.offset += count,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    return Ok(false);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(true)
    }
}

struct NonBlockingPipe<R> {
    stream: R,
    bytes: Vec<u8>,
    closed: bool,
}

impl<R: Read + AsRawFd> NonBlockingPipe<R> {
    fn new(stream: R) -> io::Result<Self> {
        NonBlockingFd(stream.as_raw_fd()).enable()?;
        Ok(Self {
            stream,
            bytes: Vec::new(),
            closed: false,
        })
    }

    fn drain(
        &mut self,
        total_used: &mut usize,
        options: &BoundedProcessOptions,
    ) -> Result<(), ProcessError> {
        if self.closed {
            return Ok(());
        }
        let mut buffer = [0u8; 65536];
        loop {
            let count = match self.stream.read(&mut buffer) {
                Ok(0) => {
                    self.closed = true;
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
                self.bytes.len().saturating_add(count)
            };
            if used > options.max_output_bytes {
                return Err(ProcessError::OutputLimitExceeded(options.max_output_bytes));
            }
            *total_used = total_used.saturating_add(count);
            self.bytes.extend_from_slice(&buffer[..count]);
        }
    }
}

struct PipeFds {
    fds: [libc::pollfd; 3],
    count: usize,
}

impl PipeFds {
    fn from_pipes<R1: AsRawFd, R2: AsRawFd>(
        stdout: &NonBlockingPipe<R1>,
        stderr: Option<&NonBlockingPipe<R2>>,
        stdin: Option<&StdinWriter>,
    ) -> Self {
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
        Self { fds, count }
    }

    fn wait(mut self, timeout: Duration) {
        if self.count == 0 {
            thread::sleep(timeout.min(Duration::from_millis(1)));
            return;
        }
        let wait_ms = timeout.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        unsafe {
            libc::poll(self.fds.as_mut_ptr(), self.count as libc::nfds_t, wait_ms);
        }
    }
}
