use std::error::Error;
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

impl Default for BoundedProcessOptions {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(30),
            max_output_bytes: 1024 * 1024,
            combined_limit: false,
            grace: Duration::from_millis(50),
            drain_timeout: Duration::from_millis(250),
            stdin: None,
            capture_stderr: true,
            kill_group_on_exit: true,
        }
    }
}

impl From<(Duration, usize)> for BoundedProcessOptions {
    fn from((timeout, max_output_bytes): (Duration, usize)) -> Self {
        Self {
            timeout,
            max_output_bytes,
            ..Self::default()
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

impl Error for ProcessError {}

pub struct Reaper(pub Child);

impl TryFrom<Reaper> for () {
    type Error = io::Error;

    fn try_from(Reaper(mut child): Reaper) -> io::Result<Self> {
        IoTaskPool::get_or_init(TaskPool::new)
            .spawn(async move {
                let _ = child.wait();
            })
            .detach();
        Ok(())
    }
}
