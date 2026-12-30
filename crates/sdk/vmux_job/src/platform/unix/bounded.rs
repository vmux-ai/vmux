use std::cell::Cell;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, Stdio};
use std::rc::Rc;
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
        let mut group = OwnedProcessGroup::try_from((&mut command, options.grace))
            .map_err(ProcessError::Spawn)?;
        let child = group.as_mut();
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
        let total_used = Rc::new(Cell::new(0usize));
        let stdout = NonBlockingPipe::try_from((
            stdout_pipe,
            options.max_output_bytes,
            options.combined_limit,
            Rc::clone(&total_used),
        ))
        .map_err(ProcessError::Io)?;
        let stderr = stderr_pipe
            .map(|pipe| {
                NonBlockingPipe::try_from((
                    pipe,
                    options.max_output_bytes,
                    options.combined_limit,
                    Rc::clone(&total_used),
                ))
            })
            .transpose()
            .map_err(ProcessError::Io)?;
        let stdin = match (stdin_pipe, stdin_bytes) {
            (Some(stream), Some(bytes)) => {
                Some(StdinWriter::try_from((stream, bytes)).map_err(ProcessError::Io)?)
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

impl<F: Fn() -> bool> TryFrom<(BoundedRunner, F)> for BoundedOutput {
    type Error = ProcessError;

    fn try_from((mut runner, is_canceled): (BoundedRunner, F)) -> Result<Self, ProcessError> {
        let deadline = Deadline::from(runner.options.timeout);
        let (mut status, mut drain_deadline) = (None, None);
        let exit_status = loop {
            if is_canceled() {
                let _ = OwnedProcessGroupIo::from(&mut runner.group);
                return Err(ProcessError::Canceled);
            }
            if bool::from(&deadline) {
                let _ = OwnedProcessGroupIo::from(&mut runner.group);
                return Err(ProcessError::TimedOut);
            }
            if let Some(writer) = runner.stdin.as_mut() {
                match bool::try_from(writer) {
                    Ok(true) => runner.stdin = None,
                    Ok(false) => {}
                    Err(error) => {
                        runner.stdin_error = Some(error);
                        runner.stdin = None;
                    }
                }
            }
            let read_result =
                <()>::try_from(&mut runner.stdout).and_then(|()| match runner.stderr.as_mut() {
                    Some(pipe) => <()>::try_from(pipe),
                    None => Ok(()),
                });
            if let Err(error) = read_result {
                let _ = OwnedProcessGroupIo::from(&mut runner.group);
                return Err(error);
            }
            if status.is_none()
                && !runner.group.child.reaped
                && let Some(child) = runner.group.child.child.as_mut()
            {
                status = child.try_wait().map_err(ProcessError::Io)?;
                if status.is_some() {
                    runner.group.child.reaped = true;
                }
            }
            let drained =
                runner.stdout.closed && runner.stderr.as_ref().is_none_or(|pipe| pipe.closed);
            if let Some(exit_status) = status {
                if runner.options.kill_group_on_exit && drain_deadline.is_none() {
                    if let Some(child) = &runner.group.child.child {
                        if let Ok(group) = ProcessGroup::try_from(child.id()) {
                            let _ = <()>::try_from(&group);
                        }
                        runner.group.child.group_cleaned = true;
                    }
                    drain_deadline = Some(Deadline::from(runner.options.drain_timeout));
                    if !drained {
                        continue;
                    }
                }
                if drained {
                    break exit_status;
                }
                if let Some(limit) = &drain_deadline {
                    if bool::from(limit) {
                        return Err(ProcessError::PipesRemainedOpen);
                    }
                    let wait = Option::<Duration>::from(limit)
                        .map_or(Duration::from_millis(5), |remaining| {
                            remaining.min(Duration::from_millis(5))
                        });
                    let _ = i32::from(PipeFds::from((
                        &runner.stdout,
                        runner.stderr.as_ref(),
                        runner.stdin.as_ref(),
                        wait,
                    )));
                    continue;
                }
            }
            let wait = Option::<Duration>::from(&deadline)
                .map_or(Duration::from_millis(10), |remaining| {
                    remaining.min(Duration::from_millis(10))
                });
            let _ = i32::from(PipeFds::from((
                &runner.stdout,
                runner.stderr.as_ref(),
                runner.stdin.as_ref(),
                wait,
            )));
        };
        if let Some(error) = runner.stdin_error
            && (exit_status.success() || error.kind() != io::ErrorKind::BrokenPipe)
        {
            return Err(ProcessError::Io(error));
        }
        Ok(Self {
            status: exit_status,
            stdout: runner.stdout.bytes,
            stderr: runner.stderr.map(|pipe| pipe.bytes).unwrap_or_default(),
        })
    }
}

struct StdinWriter {
    stream: ChildStdin,
    bytes: Vec<u8>,
    offset: usize,
}

impl TryFrom<(ChildStdin, Vec<u8>)> for StdinWriter {
    type Error = io::Error;

    fn try_from((stream, bytes): (ChildStdin, Vec<u8>)) -> io::Result<Self> {
        let fd = stream.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            stream,
            bytes,
            offset: 0,
        })
    }
}

impl TryFrom<&mut StdinWriter> for bool {
    type Error = io::Error;

    fn try_from(writer: &mut StdinWriter) -> Result<Self, Self::Error> {
        while writer.offset < writer.bytes.len() {
            match writer.stream.write(&writer.bytes[writer.offset..]) {
                Ok(0) => {
                    return Err(io::Error::new(
                        io::ErrorKind::WriteZero,
                        "failed to write child stdin",
                    ));
                }
                Ok(count) => writer.offset += count,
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
    max_output_bytes: usize,
    combined_limit: bool,
    total_used: Rc<Cell<usize>>,
}

impl<R: Read + AsRawFd> TryFrom<(R, usize, bool, Rc<Cell<usize>>)> for NonBlockingPipe<R> {
    type Error = io::Error;

    fn try_from(
        (stream, max_output_bytes, combined_limit, total_used): (R, usize, bool, Rc<Cell<usize>>),
    ) -> io::Result<Self> {
        let fd = stream.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            stream,
            bytes: Vec::new(),
            closed: false,
            max_output_bytes,
            combined_limit,
            total_used,
        })
    }
}

impl<R: Read + AsRawFd> TryFrom<&mut NonBlockingPipe<R>> for () {
    type Error = ProcessError;

    fn try_from(pipe: &mut NonBlockingPipe<R>) -> Result<(), Self::Error> {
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
            let total = pipe.total_used.get();
            let used = if pipe.combined_limit {
                total.saturating_add(count)
            } else {
                pipe.bytes.len().saturating_add(count)
            };
            if used > pipe.max_output_bytes {
                return Err(ProcessError::OutputLimitExceeded(pipe.max_output_bytes));
            }
            pipe.total_used.set(total.saturating_add(count));
            pipe.bytes.extend_from_slice(&buffer[..count]);
        }
    }
}

struct PipeFds {
    fds: [libc::pollfd; 3],
    count: usize,
    timeout: Duration,
}

impl<R1: AsRawFd, R2: AsRawFd>
    From<(
        &NonBlockingPipe<R1>,
        Option<&NonBlockingPipe<R2>>,
        Option<&StdinWriter>,
        Duration,
    )> for PipeFds
{
    fn from(
        (stdout, stderr, stdin, timeout): (
            &NonBlockingPipe<R1>,
            Option<&NonBlockingPipe<R2>>,
            Option<&StdinWriter>,
            Duration,
        ),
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
        Self {
            fds,
            count,
            timeout,
        }
    }
}

impl From<PipeFds> for i32 {
    fn from(mut pipes: PipeFds) -> Self {
        if pipes.count == 0 {
            thread::sleep(pipes.timeout.min(Duration::from_millis(1)));
            return 0;
        }
        let wait_ms = pipes.timeout.as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        unsafe { libc::poll(pipes.fds.as_mut_ptr(), pipes.count as libc::nfds_t, wait_ms) }
    }
}
