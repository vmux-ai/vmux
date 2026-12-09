#[cfg(any(feature = "development", test))]
use std::collections::VecDeque;
use std::fmt;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
#[cfg(any(feature = "development", test))]
use std::os::unix::process::ExitStatusExt;
#[cfg(any(feature = "development", test))]
use std::process::ExitStatus;
use std::process::{Command, Output, Stdio};
#[cfg(any(feature = "development", test))]
use std::sync::{Arc, Mutex};
use std::thread;

use crate::Result;
use crate::signals::SignalDriver;

pub struct Execution {
    command: Command,
}

impl Execution {
    pub fn new(command: Command) -> Self {
        Self { command }
    }

    #[cfg(any(feature = "development", test))]
    pub fn run(&mut self) -> Result<()> {
        SignalDriver::check()?;
        self.command.process_group(0);
        if !crate::driver::tui::LiveProgress::is_quiet() {
            let mut child = self.command.spawn()?;
            let mut group = SignalDriver::track(child.id());
            let status = group.wait(&mut child, false);
            SignalDriver::check()?;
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
        let mut group = SignalDriver::track(child.id());
        let tail = Arc::new(Mutex::new(VecDeque::<String>::with_capacity(120)));
        let stdout = child.stdout.take().ok_or("Missing command output")?;
        let stderr = child.stderr.take().ok_or("Missing command error output")?;
        let out_tail = Arc::clone(&tail);
        let out_handle = thread::spawn(move || Self::stream_progress(stdout, out_tail));
        let err_tail = Arc::clone(&tail);
        let err_handle = thread::spawn(move || Self::stream_progress(stderr, err_tail));
        let status = group.wait(&mut child, true);
        let _ = out_handle.join();
        let _ = err_handle.join();
        SignalDriver::check()?;
        let status = status?;
        if !status.success() {
            if let Ok(lines) = tail.lock()
                && !lines.is_empty()
            {
                crate::driver::tui::LiveProgress::set_failure_tail(lines.iter().cloned().collect());
            }
            return Err(Failure::status(status).into());
        }
        Ok(())
    }

    #[cfg(any(feature = "development", test))]
    fn stream_progress(mut stream: impl Read, tail: Arc<Mutex<VecDeque<String>>>) {
        const MAX_LINE_BYTES: usize = 8192;
        let mut raw = Vec::new();
        let mut discarding = false;
        let mut chunk = [0u8; 8192];
        loop {
            let count = match stream.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            for &byte in &chunk[..count] {
                if byte == b'\n' {
                    let decoded = String::from_utf8_lossy(&raw);
                    let text = decoded.trim_end_matches('\r');
                    if let Some(visible) = crate::driver::tui::LiveProgress::observe_line(text)
                        && let Ok(mut buf) = tail.lock()
                    {
                        for line in visible.lines() {
                            if buf.len() >= 120 {
                                buf.pop_front();
                            }
                            buf.push_back(line.to_owned());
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
            if let Some(visible) = crate::driver::tui::LiveProgress::observe_line(text)
                && let Ok(mut buf) = tail.lock()
            {
                for line in visible.lines() {
                    if buf.len() >= 120 {
                        buf.pop_front();
                    }
                    buf.push_back(line.to_owned());
                }
            }
        }
    }

    #[cfg(any(feature = "development", test))]
    pub fn output(&mut self, input: Option<&[u8]>) -> Result<Output> {
        let output = self.output_any(input)?;
        if !output.status.success() {
            std::io::stderr().write_all(&output.stderr)?;
            return Err(Failure::status(output.status).into());
        }
        Ok(output)
    }

    pub fn output_any(&mut self, input: Option<&[u8]>) -> Result<Output> {
        SignalDriver::check()?;
        self.command
            .process_group(0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if input.is_some() {
            self.command.stdin(Stdio::piped());
        }
        let mut child = self.command.spawn()?;
        let mut group = SignalDriver::track(child.id());
        let stdout = child.stdout.take().ok_or("Missing command output")?;
        let stderr = child.stderr.take().ok_or("Missing command error output")?;
        let out = thread::spawn(move || Self::capture(stdout));
        let err = thread::spawn(move || Self::capture(stderr));
        let input = if let Some(input) = input {
            let bytes = input.to_vec();
            let mut pipe = child.stdin.take().ok_or("Missing command input")?;
            Some(thread::spawn(move || pipe.write_all(&bytes)))
        } else {
            None
        };
        let status = group.wait(&mut child, true);
        let stdout = out.join().map_err(|_| "Command output reader panicked")??;
        let stderr = err.join().map_err(|_| "Command error reader panicked")??;
        let input = if let Some(input) = input {
            input.join().map_err(|_| "Command input writer panicked")?
        } else {
            Ok(())
        };
        SignalDriver::check()?;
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

    fn capture(mut stream: impl Read) -> std::io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut buffer = [0; 8192];
        let mut oversized = false;
        #[cfg(feature = "development")]
        let mut pending = String::new();
        #[cfg(feature = "development")]
        let quiet = crate::driver::tui::LiveProgress::is_quiet();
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
                    crate::driver::tui::LiveProgress::observe_line(line);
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
            crate::driver::tui::LiveProgress::observe_line(pending.trim_end_matches('\r'));
        }
        if oversized {
            return Err(std::io::Error::other("Tool output exceeds 16 MiB"));
        }
        Ok(bytes)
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
    pub fn from_error(error: Box<dyn std::error::Error + Send + Sync>) -> Self {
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
    pub(crate) fn status(status: ExitStatus) -> Self {
        let code = match status.code() {
            Some(code) => code,
            None => 128 + status.signal().unwrap_or(1),
        };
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

impl std::error::Error for Failure {}
