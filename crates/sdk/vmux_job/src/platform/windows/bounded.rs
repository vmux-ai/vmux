use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::{ChildStdin, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use super::{BoundedOutput, Deadline, OwnedProcessGroup, OwnedProcessGroupIo, ProcessGroup};
use crate::handle::{BoundedProcessOptions, ProcessError};
use crate::platform::win32_spec::{JOB_TERMINATION_EXIT_CODE, Win32BoundedReadSpec};

pub(super) struct BoundedRunner {
    group: OwnedProcessGroup,
    stdout: PipeCollector,
    stderr: Option<PipeCollector>,
    stdin: Option<Receiver<io::Result<()>>>,
    stop: Arc<AtomicBool>,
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
        let shared_total = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let stdout = PipeCollector::spawn(
            stdout_pipe,
            options.max_output_bytes,
            options.combined_limit,
            Arc::clone(&shared_total),
            Arc::clone(&stop),
        );
        let stderr = stderr_pipe.map(|pipe| {
            PipeCollector::spawn(
                pipe,
                options.max_output_bytes,
                options.combined_limit,
                Arc::clone(&shared_total),
                Arc::clone(&stop),
            )
        });
        let stdin = match (stdin_pipe, stdin_bytes) {
            (Some(stream), Some(bytes)) => Some(StdinPump::spawn(stream, bytes)),
            _ => None,
        };
        Ok(Self {
            group,
            stdout,
            stderr,
            stdin,
            stop,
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
        let stdin_error = self
            .stdin
            .take()
            .and_then(|rx| rx.try_recv().ok())
            .and_then(Result::err);
        if let Some(error) = stdin_error
            && (status.success() || error.kind() != io::ErrorKind::BrokenPipe)
        {
            return Err(ProcessError::Io(error));
        }
        Ok(BoundedOutput {
            status,
            stdout: self.stdout.bytes.unwrap_or_default(),
            stderr: self
                .stderr
                .and_then(|collector| collector.bytes)
                .unwrap_or_default(),
        })
    }

    fn pump(&mut self, is_canceled: &impl Fn() -> bool) -> Result<ExitStatus, ProcessError> {
        let deadline = Deadline::after(self.options.timeout);
        let (mut status, mut drain_deadline) = (None, None);
        loop {
            if is_canceled() {
                self.stop.store(true, Ordering::Release);
                OwnedProcessGroupIo::kill_and_reap(&mut self.group);
                return Err(ProcessError::Canceled);
            }
            if deadline.reached() {
                self.stop.store(true, Ordering::Release);
                OwnedProcessGroupIo::kill_and_reap(&mut self.group);
                return Err(ProcessError::TimedOut);
            }
            if let Err(error) = self.poll_pipes() {
                self.stop.store(true, Ordering::Release);
                OwnedProcessGroupIo::kill_and_reap(&mut self.group);
                return Err(error);
            }
            if status.is_none() {
                status = self.try_wait_group().map_err(ProcessError::Io)?;
            }
            let drained =
                self.stdout.finished && self.stderr.as_ref().is_none_or(|pipe| pipe.finished);
            if let Some(exit_status) = status {
                if self.options.kill_group_on_exit && drain_deadline.is_none() {
                    if let Some(job) = self.group.job.as_ref() {
                        let _ = ProcessGroup::terminate_job(job, JOB_TERMINATION_EXIT_CODE);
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
                        self.stop.store(true, Ordering::Release);
                        return Err(ProcessError::PipesRemainedOpen);
                    }
                    thread::sleep(limit.remaining(Duration::from_millis(5)));
                    continue;
                }
            }
            thread::sleep(deadline.remaining(Duration::from_millis(10)));
        }
    }

    fn poll_pipes(&mut self) -> Result<(), ProcessError> {
        self.stdout.poll()?;
        if let Some(stderr) = self.stderr.as_mut() {
            stderr.poll()?;
        }
        Ok(())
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

struct PipeCollector {
    rx: Receiver<Result<Vec<u8>, ProcessError>>,
    bytes: Option<Vec<u8>>,
    finished: bool,
}

impl PipeCollector {
    fn spawn<R: Read + Send + 'static>(
        mut stream: R,
        max_bytes: usize,
        combined: bool,
        shared_total: Arc<AtomicUsize>,
        stop: Arc<AtomicBool>,
    ) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 65536];
            loop {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                let count = match stream.read(&mut buffer) {
                    Ok(0) => {
                        let _ = tx.send(Ok(bytes));
                        return;
                    }
                    Ok(count) => count,
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        let _ = tx.send(Err(ProcessError::Io(error)));
                        return;
                    }
                };
                let used = if combined {
                    shared_total
                        .fetch_add(count, Ordering::AcqRel)
                        .saturating_add(count)
                } else {
                    bytes.len().saturating_add(count)
                };
                if used > max_bytes {
                    let _ = tx.send(Err(ProcessError::OutputLimitExceeded(max_bytes)));
                    return;
                }
                bytes.extend_from_slice(&buffer[..count]);
            }
        });
        Self {
            rx,
            bytes: None,
            finished: false,
        }
    }

    fn poll(&mut self) -> Result<(), ProcessError> {
        if self.finished {
            return Ok(());
        }
        match self.rx.try_recv() {
            Ok(Ok(bytes)) => {
                self.bytes = Some(bytes);
                self.finished = true;
                Ok(())
            }
            Ok(Err(error)) => {
                self.finished = true;
                Err(error)
            }
            Err(mpsc::TryRecvError::Empty) => Ok(()),
            Err(mpsc::TryRecvError::Disconnected) => {
                self.finished = true;
                Ok(())
            }
        }
    }
}

struct StdinPump {
    stream: ChildStdin,
    bytes: Vec<u8>,
}

impl StdinPump {
    fn spawn(stream: ChildStdin, bytes: Vec<u8>) -> Receiver<io::Result<()>> {
        let mut pump = Self { stream, bytes };
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let result = pump.stream.write_all(&pump.bytes);
            drop(pump.stream);
            let _ = tx.send(result);
        });
        rx
    }
}

pub(super) struct BoundedFileReader {
    spec: Win32BoundedReadSpec,
}

impl BoundedFileReader {
    pub(super) const fn new(spec: Win32BoundedReadSpec) -> Self {
        Self { spec }
    }

    pub(super) fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut options = OpenOptions::new();
        options.read(true);
        let flags = self.spec.open_flags();
        if flags != 0 {
            options.custom_flags(flags);
        }
        let file = options.open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || !self.spec.accepts_attributes(metadata.file_attributes()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path must reference a regular non-reparse file",
            ));
        }
        if !self.spec.accepts_size(metadata.len()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("file exceeds {} bytes", self.spec.max_bytes),
            ));
        }
        let mut bytes = Vec::new();
        let limit = self.spec.max_bytes as u64;
        file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
        if !self.spec.accepts_size(bytes.len() as u64) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("file exceeds {} bytes", self.spec.max_bytes),
            ));
        }
        Ok(bytes)
    }
}
