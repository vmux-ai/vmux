use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::process::{Command, Stdio};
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
        let mut group = OwnedProcessGroup::try_from((&mut command, options.grace))
            .map_err(ProcessError::Spawn)?;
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
        let stdout = PipeCollector::from((
            stdout_pipe,
            options.max_output_bytes,
            options.combined_limit,
            Arc::clone(&shared_total),
            Arc::clone(&stop),
        ));
        let stderr = stderr_pipe.map(|pipe| {
            PipeCollector::from((
                pipe,
                options.max_output_bytes,
                options.combined_limit,
                Arc::clone(&shared_total),
                Arc::clone(&stop),
            ))
        });
        let stdin = match (stdin_pipe, stdin_bytes) {
            (Some(mut stream), Some(bytes)) => {
                let (tx, rx) = mpsc::sync_channel(1);
                thread::spawn(move || {
                    let result = stream.write_all(&bytes);
                    drop(stream);
                    let _ = tx.send(result);
                });
                Some(rx)
            }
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

impl<F: Fn() -> bool> TryFrom<(BoundedRunner, F)> for BoundedOutput {
    type Error = ProcessError;

    fn try_from((mut runner, is_canceled): (BoundedRunner, F)) -> Result<Self, Self::Error> {
        let deadline = Deadline::from(runner.options.timeout);
        let (mut status, mut drain_deadline) = (None, None);
        let exit_status = loop {
            if is_canceled() {
                runner.stop.store(true, Ordering::Release);
                OwnedProcessGroupIo::kill_and_reap(&mut runner.group);
                return Err(ProcessError::Canceled);
            }
            if bool::from(&deadline) {
                runner.stop.store(true, Ordering::Release);
                OwnedProcessGroupIo::kill_and_reap(&mut runner.group);
                return Err(ProcessError::TimedOut);
            }
            let poll_result =
                <()>::try_from(&mut runner.stdout).and_then(|()| match runner.stderr.as_mut() {
                    Some(stderr) => <()>::try_from(stderr),
                    None => Ok(()),
                });
            if let Err(error) = poll_result {
                runner.stop.store(true, Ordering::Release);
                OwnedProcessGroupIo::kill_and_reap(&mut runner.group);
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
                runner.stdout.finished && runner.stderr.as_ref().is_none_or(|pipe| pipe.finished);
            if let Some(exit_status) = status {
                if runner.options.kill_group_on_exit && drain_deadline.is_none() {
                    if let Some(job) = runner.group.job.as_ref() {
                        let _ = ProcessGroup::try_from((job, JOB_TERMINATION_EXIT_CODE));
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
                        runner.stop.store(true, Ordering::Release);
                        return Err(ProcessError::PipesRemainedOpen);
                    }
                    thread::sleep(
                        Option::<Duration>::from(limit)
                            .map_or(Duration::from_millis(5), |remaining| {
                                remaining.min(Duration::from_millis(5))
                            }),
                    );
                    continue;
                }
            }
            thread::sleep(
                Option::<Duration>::from(&deadline)
                    .map_or(Duration::from_millis(10), |remaining| {
                        remaining.min(Duration::from_millis(10))
                    }),
            );
        };
        let stdin_error = runner
            .stdin
            .take()
            .and_then(|rx| rx.try_recv().ok())
            .and_then(Result::err);
        if let Some(error) = stdin_error
            && (exit_status.success() || error.kind() != io::ErrorKind::BrokenPipe)
        {
            return Err(ProcessError::Io(error));
        }
        Ok(Self {
            status: exit_status,
            stdout: runner.stdout.bytes.unwrap_or_default(),
            stderr: runner
                .stderr
                .and_then(|collector| collector.bytes)
                .unwrap_or_default(),
        })
    }
}

struct PipeCollector {
    rx: Receiver<Result<Vec<u8>, ProcessError>>,
    bytes: Option<Vec<u8>>,
    finished: bool,
}

impl<R: Read + Send + 'static> From<(R, usize, bool, Arc<AtomicUsize>, Arc<AtomicBool>)>
    for PipeCollector
{
    fn from(
        (mut stream, max_bytes, combined, shared_total, stop): (
            R,
            usize,
            bool,
            Arc<AtomicUsize>,
            Arc<AtomicBool>,
        ),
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
}

impl TryFrom<&mut PipeCollector> for () {
    type Error = ProcessError;

    fn try_from(collector: &mut PipeCollector) -> Result<(), Self::Error> {
        if collector.finished {
            return Ok(());
        }
        match collector.rx.try_recv() {
            Ok(Ok(bytes)) => {
                collector.bytes = Some(bytes);
                collector.finished = true;
                Ok(())
            }
            Ok(Err(error)) => {
                collector.finished = true;
                Err(error)
            }
            Err(mpsc::TryRecvError::Empty) => Ok(()),
            Err(mpsc::TryRecvError::Disconnected) => {
                collector.finished = true;
                Ok(())
            }
        }
    }
}

pub(super) struct BoundedFileReader {
    pub(super) bytes: Vec<u8>,
}

impl TryFrom<(Win32BoundedReadSpec, &Path)> for BoundedFileReader {
    type Error = io::Error;

    fn try_from((spec, path): (Win32BoundedReadSpec, &Path)) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        let flags = u32::from(spec);
        if flags != 0 {
            options.custom_flags(flags);
        }
        let file = options.open(path)?;
        let metadata = file.metadata()?;
        if !metadata.is_file()
            || Win32BoundedReadSpec::try_from((spec, metadata.file_attributes())).is_err()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "path must reference a regular non-reparse file",
            ));
        }
        if Win32BoundedReadSpec::try_from((spec, metadata.len())).is_err() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("file exceeds {} bytes", spec.max_bytes),
            ));
        }
        let mut bytes = Vec::new();
        let limit = spec.max_bytes as u64;
        file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
        if Win32BoundedReadSpec::try_from((spec, bytes.len() as u64)).is_err() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("file exceeds {} bytes", spec.max_bytes),
            ));
        }
        Ok(Self { bytes })
    }
}
