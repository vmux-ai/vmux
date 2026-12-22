use std::fmt;
use std::io;
use std::process::Child;
use std::time::Duration;

use bevy_tasks::{IoTaskPool, TaskPool};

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

pub trait Reaper {
    fn start(self) -> io::Result<()>;
}

impl Reaper for Child {
    fn start(mut self) -> io::Result<()> {
        IoTaskPool::get_or_init(TaskPool::new)
            .spawn(async move {
                let _ = self.wait();
            })
            .detach();
        Ok(())
    }
}
