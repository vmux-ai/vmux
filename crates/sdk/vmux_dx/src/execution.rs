#[cfg(any(feature = "development", test))]
use std::collections::VecDeque;
use std::error::Error;
use std::fmt;
use std::io::{self, Read, Write};
#[cfg(any(feature = "development", test))]
use std::process::ExitStatus;
use std::process::{Command, Output, Stdio};
#[cfg(any(feature = "development", test))]
use std::sync::Arc;
#[cfg(any(feature = "development", test))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;

use crate::Result;
#[cfg(feature = "development")]
use crate::tui::progress_feed::{CargoLineObserver, FailureTailSet, ProgressFeed};

pub struct Execution {
    command: Command,
    cancel: vmux_job::CancelToken,
}

impl Execution {
    pub fn new(command: Command) -> Self {
        Self {
            command,
            cancel: vmux_job::CancelToken::none(),
        }
    }

    pub fn with_cancel(mut self, cancel: &vmux_job::CancelToken) -> Self {
        self.cancel = cancel.clone();
        self
    }

    #[cfg(any(feature = "development", test))]
    pub fn run(&mut self) -> Result<()> {
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        let _ = crate::platform::ProcessGroupConfigured::from(&mut self.command);
        if !ProgressFeed::global().is_quiet() {
            let mut child = self.command.spawn()?;
            let mut group = crate::platform::TrackedSignalGroup::from(child.id()).0;
            let status = group.wait(&mut child, false, &self.cancel);
            crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
            let status = status?;
            if !status.success() {
                return Err(Failure::status(status).into());
            }
            return Ok(());
        }
        self.command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = self.command.spawn()?;
        let mut group = crate::platform::TrackedSignalGroup::from(child.id()).0;
        let sequence = Arc::new(AtomicU64::new(0));
        let stdout = child.stdout.take().ok_or("Missing command output")?;
        let stderr = child.stderr.take().ok_or("Missing command error output")?;
        let out_seq = Arc::clone(&sequence);
        let out_handle = thread::spawn(move || ProgressStream::from((stdout, out_seq)).0);
        let err_handle = thread::spawn(move || ProgressStream::from((stderr, sequence)).0);
        let status = group.wait(&mut child, true, &self.cancel);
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
                let _ = FailureTailSet::from((ProgressFeed::global(), tail));
            }
            return Err(Failure::status(status).into());
        }
        Ok(())
    }

    #[cfg(any(feature = "development", test))]
    pub fn output(&mut self, input: Option<&[u8]>) -> Result<Output> {
        let output = self.output_any(input)?;
        if !output.status.success() {
            io::stderr().write_all(&output.stderr)?;
            return Err(Failure::status(output.status).into());
        }
        Ok(output)
    }

    pub fn output_any(&mut self, input: Option<&[u8]>) -> Result<Output> {
        crate::platform::SignalChecked::try_from(()).map(|value| value.0)?;
        let _ = crate::platform::ProcessGroupConfigured::from(&mut self.command);
        self.command.stdout(Stdio::piped()).stderr(Stdio::piped());
        if input.is_some() {
            self.command.stdin(Stdio::piped());
        }
        let mut child = self.command.spawn()?;
        let mut group = crate::platform::TrackedSignalGroup::from(child.id()).0;
        let stdout = child.stdout.take().ok_or("Missing command output")?;
        let stderr = child.stderr.take().ok_or("Missing command error output")?;
        let out = thread::spawn(move || CapturedStream::try_from((stdout,)).map(|stream| stream.0));
        let err = thread::spawn(move || CapturedStream::try_from((stderr,)).map(|stream| stream.0));
        let input = if let Some(input) = input {
            let bytes = input.to_vec();
            let mut pipe = child.stdin.take().ok_or("Missing command input")?;
            Some(thread::spawn(move || pipe.write_all(&bytes)))
        } else {
            None
        };
        let status = group.wait(&mut child, true, &self.cancel);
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
        }
        Ok(Output {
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
                    if let Some(visible) =
                        Option::<String>::from(CargoLineObserver(ProgressFeed::global(), text))
                    {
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
            if let Some(visible) =
                Option::<String>::from(CargoLineObserver(ProgressFeed::global(), text))
            {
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
        let quiet = ProgressFeed::global().is_quiet();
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
                    let _ = Option::<String>::from(CargoLineObserver(ProgressFeed::global(), line));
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
            let _ = Option::<String>::from(CargoLineObserver(
                ProgressFeed::global(),
                pending.trim_end_matches('\r'),
            ));
        }
        if oversized {
            return Err(io::Error::other("Tool output exceeds 16 MiB"));
        }
        Ok(Self(bytes))
    }
}

#[derive(Debug, Clone)]
pub struct Failure {
    #[cfg(any(feature = "development", test))]
    code: i32,
    message: String,
}

impl Failure {
    #[cfg(feature = "development")]
    pub fn context(mut self, context: &str) -> Self {
        self.message = format!("{context}: {}", self.message);
        self
    }

    #[cfg(feature = "development")]
    pub fn from_error(error: Box<dyn Error + Send + Sync>) -> Self {
        match error.downcast::<Self>() {
            Ok(error) => *error,
            Err(error) => Self::message(error.to_string()),
        }
    }

    #[cfg(feature = "development")]
    pub fn message(message: impl Into<String>) -> Self {
        Self {
            code: 1,
            message: message.into(),
        }
    }

    #[cfg(any(feature = "development", test))]
    pub fn status(status: ExitStatus) -> Self {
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

    pub fn interrupted(signal: i32) -> Self {
        Self {
            #[cfg(any(feature = "development", test))]
            code: 128 + signal,
            message: format!("Build cancelled by signal {signal}"),
        }
    }

    #[cfg(any(feature = "development", test))]
    pub fn code(&self) -> i32 {
        self.code
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for Failure {}
