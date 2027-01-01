#[cfg(any(feature = "development", test))]
use std::collections::VecDeque;
use std::error::Error;
use std::fmt;
use std::io::{self, Read, Write};
use std::process::{Command, ExitStatus, Output, Stdio};
#[cfg(any(feature = "development", test))]
use std::sync::Arc;
#[cfg(any(feature = "development", test))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use crate::Result;
#[cfg(feature = "development")]
use crate::tui::progress_feed::{CargoLineObserver, FEED, FailureTailSet};

pub struct Execution {
    pub command: Command,
    pub cancel: vmux_job::CancelToken,
    pub input: Option<Vec<u8>>,
    pub check_status: bool,
}

impl From<Command> for Execution {
    fn from(command: Command) -> Self {
        Self {
            command,
            cancel: vmux_job::CancelToken::default(),
            input: None,
            check_status: true,
        }
    }
}

impl From<(Command, &vmux_job::CancelToken)> for Execution {
    fn from((command, cancel): (Command, &vmux_job::CancelToken)) -> Self {
        Self {
            command,
            cancel: cancel.clone(),
            input: None,
            check_status: true,
        }
    }
}

impl From<(Command, bool)> for Execution {
    fn from((command, check_status): (Command, bool)) -> Self {
        Self {
            command,
            cancel: vmux_job::CancelToken::default(),
            input: None,
            check_status,
        }
    }
}

impl From<(Command, &[u8])> for Execution {
    fn from((command, input): (Command, &[u8])) -> Self {
        Self {
            command,
            cancel: vmux_job::CancelToken::default(),
            input: Some(input.to_vec()),
            check_status: true,
        }
    }
}

impl From<(Command, &Vec<u8>)> for Execution {
    fn from((command, input): (Command, &Vec<u8>)) -> Self {
        Self::from((command, input.as_slice()))
    }
}

impl From<(Command, &vmux_job::CancelToken, bool)> for Execution {
    fn from((command, cancel, check_status): (Command, &vmux_job::CancelToken, bool)) -> Self {
        Self {
            command,
            cancel: cancel.clone(),
            input: None,
            check_status,
        }
    }
}

impl<B: AsRef<[u8]>> From<(Command, &vmux_job::CancelToken, Option<B>, bool)> for Execution {
    fn from(
        (command, cancel, input, check_status): (Command, &vmux_job::CancelToken, Option<B>, bool),
    ) -> Self {
        Self {
            command,
            cancel: cancel.clone(),
            input: input.map(|bytes| bytes.as_ref().to_vec()),
            check_status,
        }
    }
}

#[cfg(any(feature = "development", test))]
impl TryFrom<Execution> for () {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(mut execution: Execution) -> Result<Self> {
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        let _ = crate::platform::ProcessGroupConfigured::from(&mut execution.command);
        if !bool::from(&*FEED) {
            let child = execution.command.spawn()?;
            let mut group = crate::platform::TrackedSignalGroup::from(child.id()).0;
            group.child = Some(child);
            group.kill_stragglers = false;
            group.cancel = execution.cancel;
            let status = ExitStatus::try_from(&mut group);
            crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
            let status = status?;
            if !status.success() {
                return Err(Failure::from(status).into());
            }
            return Ok(());
        }
        execution
            .command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = execution.command.spawn()?;
        let mut group = crate::platform::TrackedSignalGroup::from(child.id()).0;
        let sequence = Arc::new(AtomicU64::new(0));
        let stdout = child.stdout.take().ok_or("Missing command output")?;
        let stderr = child.stderr.take().ok_or("Missing command error output")?;
        let out_seq = Arc::clone(&sequence);
        let out_handle = thread::spawn(move || ProgressStream::from((stdout, out_seq)).0);
        let err_handle = thread::spawn(move || ProgressStream::from((stderr, sequence)).0);
        group.child = Some(child);
        group.kill_stragglers = true;
        group.cancel = execution.cancel;
        let status = ExitStatus::try_from(&mut group);
        let mut lines: Vec<(u64, String)> =
            out_handle.join().unwrap_or_default().into_iter().collect();
        lines.extend(err_handle.join().unwrap_or_default());
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        let status = status?;
        if !status.success() {
            if !lines.is_empty() {
                lines.sort_by_key(|(index, _)| *index);
                let start = lines.len().saturating_sub(120);
                let tail = lines.drain(start..).map(|(_, line)| line).collect();
                let _ = FailureTailSet::from((&*FEED, tail));
            }
            return Err(Failure::from(status).into());
        }
        Ok(())
    }
}

impl TryFrom<Execution> for Output {
    type Error = Box<dyn Error + Send + Sync>;

    fn try_from(mut execution: Execution) -> Result<Self> {
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        let _ = crate::platform::ProcessGroupConfigured::from(&mut execution.command);
        execution
            .command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if execution.input.is_some() {
            execution.command.stdin(Stdio::piped());
        }
        let mut child = execution.command.spawn()?;
        let mut group = crate::platform::TrackedSignalGroup::from(child.id()).0;
        let stdout = child.stdout.take().ok_or("Missing command output")?;
        let stderr = child.stderr.take().ok_or("Missing command error output")?;
        let out = thread::spawn(move || CapturedStream::try_from((stdout,)).map(|stream| stream.0));
        let err = thread::spawn(move || CapturedStream::try_from((stderr,)).map(|stream| stream.0));
        let input = if let Some(bytes) = execution.input {
            let mut pipe = child.stdin.take().ok_or("Missing command input")?;
            Some(thread::spawn(move || pipe.write_all(&bytes)))
        } else {
            None
        };
        group.child = Some(child);
        group.kill_stragglers = true;
        group.cancel = execution.cancel;
        let status = ExitStatus::try_from(&mut group);
        let stdout = out.join().map_err(|_| "Command output reader panicked")??;
        let stderr = err.join().map_err(|_| "Command error reader panicked")??;
        let input = match input {
            Some(handle) => handle.join().map_err(|_| "Command input writer panicked")?,
            None => Ok(()),
        };
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        let status = status?;
        if status.success() {
            input?;
        } else if execution.check_status {
            io::stderr().write_all(&stderr)?;
            return Err(Failure::from(status).into());
        }
        Ok(Self {
            status,
            stdout,
            stderr,
        })
    }
}

#[cfg(any(feature = "development", test))]
struct ProgressStream(VecDeque<(u64, String)>);

#[cfg(any(feature = "development", test))]
impl<R: Read> From<(R, Arc<AtomicU64>)> for ProgressStream {
    fn from((mut stream, sequence): (R, Arc<AtomicU64>)) -> Self {
        const MAX_LINE_BYTES: usize = 8192;
        let mut buf = VecDeque::with_capacity(120);
        let mut raw = Vec::new();
        let mut discarding = false;
        let mut chunk = [0u8; 8192];
        loop {
            let count = match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            for &byte in &chunk[..count] {
                if byte == b'\n' {
                    let decoded = String::from_utf8_lossy(&raw);
                    let text = decoded.trim_end_matches('\r');
                    if let Some(visible) = Option::<String>::from(CargoLineObserver(&FEED, text)) {
                        for line in visible.lines() {
                            if buf.len() >= 120 {
                                buf.pop_front();
                            }
                            buf.push_back((
                                sequence.fetch_add(1, Ordering::Relaxed),
                                line.to_owned(),
                            ));
                        }
                    }
                    raw.clear();
                    discarding = false;
                } else if !discarding {
                    if raw.len() < MAX_LINE_BYTES {
                        raw.push(byte);
                    } else {
                        discarding = true;
                    }
                }
            }
        }
        if !raw.is_empty() {
            let decoded = String::from_utf8_lossy(&raw);
            let text = decoded.trim_end_matches('\r');
            if let Some(visible) = Option::<String>::from(CargoLineObserver(&FEED, text)) {
                for line in visible.lines() {
                    if buf.len() >= 120 {
                        buf.pop_front();
                    }
                    buf.push_back((sequence.fetch_add(1, Ordering::Relaxed), line.to_owned()));
                }
            }
        }
        Self(buf)
    }
}

struct CapturedStream(Vec<u8>);

impl<R: Read> TryFrom<(R,)> for CapturedStream {
    type Error = io::Error;

    fn try_from((mut stream,): (R,)) -> io::Result<Self> {
        let mut bytes = Vec::new();
        let mut buffer = [0; 8192];
        let mut oversized = false;
        #[cfg(feature = "development")]
        let mut pending = String::new();
        #[cfg(feature = "development")]
        let quiet = bool::from(&*FEED);
        loop {
            let count = stream.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            #[cfg(feature = "development")]
            if quiet {
                pending.push_str(&String::from_utf8_lossy(&buffer[..count]));
                while let Some(pos) = pending.find('\n') {
                    let line = pending
                        .get(..pos)
                        .unwrap_or_default()
                        .trim_end_matches('\r');
                    let _ = Option::<String>::from(CargoLineObserver(&FEED, line));
                    pending.drain(..=pos);
                }
                if pending.len() > 8192 {
                    pending.clear();
                }
            }
            if bytes.len() + count > 16 * 1024 * 1024 {
                oversized = true;
            }
            if !oversized {
                bytes.extend_from_slice(&buffer[..count]);
            }
        }
        #[cfg(feature = "development")]
        if quiet && !pending.is_empty() {
            let _ =
                Option::<String>::from(CargoLineObserver(&FEED, pending.trim_end_matches('\r')));
        }
        if oversized {
            return Err(io::Error::other("Tool output exceeds 16 MiB"));
        }
        Ok(Self(bytes))
    }
}

#[derive(Debug, Clone)]
pub struct Failure {
    pub code: i32,
    pub message: String,
}

impl From<(Self, &str)> for Failure {
    fn from((mut failure, context): (Self, &str)) -> Self {
        failure.message = format!("{context}: {}", failure.message);
        failure
    }
}

impl From<Box<dyn Error + Send + Sync>> for Failure {
    fn from(error: Box<dyn Error + Send + Sync>) -> Self {
        match error.downcast::<Self>() {
            Ok(error) => *error,
            Err(error) => Self::from(error.to_string()),
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self { code: 1, message }
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self {
            code: 1,
            message: message.to_owned(),
        }
    }
}

impl From<ExitStatus> for Failure {
    fn from(status: ExitStatus) -> Self {
        let code = status.code().unwrap_or_else(|| {
            128 + crate::platform::ExitStatusSignal::from(status)
                .0
                .unwrap_or(1)
        });
        Self {
            code,
            message: format!("Build command exited with {code}"),
        }
    }
}

impl From<i32> for Failure {
    fn from(signal: i32) -> Self {
        Self {
            code: 128 + signal,
            message: format!("Build cancelled by signal {signal}"),
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for Failure {}
