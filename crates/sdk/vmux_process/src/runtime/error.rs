use std::error::Error;
use std::fmt;

use vmux_api::ProcessId;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessRuntimeError {
    Unavailable,
    Cancelled,
    NotFound(ProcessId),
    AlreadyExists(ProcessId),
    SpawnFailed(String),
    NoAlternateScreen,
    NotAtEmptyShellPrompt,
    DirectoryChanged,
    DirectoryUnavailable,
    InvalidDirectoryPath(String),
    UnsupportedShell,
    DirectoryWriteFailed(String),
}

impl fmt::Display for ProcessRuntimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("process runtime unavailable"),
            Self::Cancelled => formatter.write_str("process operation was cancelled"),
            Self::NotFound(id) => write!(formatter, "process not found: {id}"),
            Self::AlreadyExists(id) => write!(formatter, "process already exists: {id}"),
            Self::SpawnFailed(detail) => formatter.write_str(detail),
            Self::NoAlternateScreen => formatter.write_str("no alternate screen active"),
            Self::NotAtEmptyShellPrompt => {
                formatter.write_str("terminal is not at an empty shell prompt")
            }
            Self::DirectoryChanged => formatter.write_str("terminal directory has changed"),
            Self::DirectoryUnavailable => formatter.write_str("terminal directory is unavailable"),
            Self::InvalidDirectoryPath(reason) => formatter.write_str(reason),
            Self::UnsupportedShell => {
                formatter.write_str("directory switching requires a supported shell")
            }
            Self::DirectoryWriteFailed(detail) => formatter.write_str(detail),
        }
    }
}

impl Error for ProcessRuntimeError {}
