use std::path::PathBuf;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(
    Component, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ShellOperationId(pub u64);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum ShellError {
    #[error("URL is empty")]
    EmptyUrl,
    #[error("URL contains control characters")]
    UrlContainsControlChars,
    #[error("invalid URL: {message}")]
    InvalidUrl { message: String },
    #[error("disallowed URL scheme `{scheme}`")]
    DisallowedUrlScheme { scheme: String },
    #[error("URL is missing a host")]
    MissingUrlHost,
    #[error("path is empty")]
    EmptyPath,
    #[error("path contains NUL byte")]
    PathContainsNul,
    #[error("path is not valid UTF-8")]
    NonUtf8Path,
    #[error("{operation} is not supported on this platform")]
    UnsupportedPlatform { operation: String },
    #[error("failed to launch {program}: {message}")]
    CommandLaunch { program: String, message: String },
    #[error("{program} exited with status {status}")]
    CommandFailed { program: String, status: String },
    #[error("shell {operation} failed: {message}")]
    Platform { operation: String, message: String },
    #[error("shell job execution failed: {message}")]
    JobExecution { message: String },
    #[error("{0}")]
    Backend(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum DeepLinkError {
    #[error("deep link URI is empty")]
    EmptyUri,
    #[error("deep link URI contains control characters")]
    ContainsControlChars,
    #[error("invalid deep link URI: {message}")]
    InvalidUri { message: String },
    #[error("unregistered deep link scheme `{scheme}`")]
    UnregisteredScheme { scheme: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellOutcome {
    Ok,
    Rejected(ShellError),
    Failed(ShellError),
}

#[derive(Resource, Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellBackend {
    #[default]
    Native,
    DryRun,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellOperationKind {
    OpenExternalUrl,
    RevealPath,
    TrashPath,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellDryRunEntry {
    pub id: ShellOperationId,
    pub kind: ShellOperationKind,
    pub target: String,
}

#[derive(Component, Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellDryRunLog {
    pub entries: Vec<ShellDryRunEntry>,
    pub fail_next: Option<ShellError>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllowedUrlSchemes {
    pub schemes: Vec<String>,
}

impl Default for AllowedUrlSchemes {
    fn default() -> Self {
        Self {
            schemes: vec![
                "http".to_string(),
                "https".to_string(),
                "mailto".to_string(),
            ],
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepLinkSchemes {
    pub schemes: Vec<String>,
}

impl Default for DeepLinkSchemes {
    fn default() -> Self {
        Self {
            schemes: vec!["vmux".to_string()],
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenExternalUrlRequest {
    pub id: ShellOperationId,
    pub url: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevealPathRequest {
    pub id: ShellOperationId,
    pub path: PathBuf,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrashPathRequest {
    pub id: ShellOperationId,
    pub path: PathBuf,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellOperationCompleted {
    pub id: ShellOperationId,
    pub outcome: ShellOutcome,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepLinkIngress {
    pub uri: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepLinkReceived {
    pub uri: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeepLinkRejected {
    pub uri: String,
    pub reason: DeepLinkError,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingOpenExternal {
    pub(crate) url: String,
    pub(crate) dry_run: bool,
    pub(crate) forced_error: Option<ShellError>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingRevealPath {
    pub(crate) path: PathBuf,
    pub(crate) dry_run: bool,
    pub(crate) forced_error: Option<ShellError>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct PendingTrashPath {
    pub(crate) path: PathBuf,
    pub(crate) dry_run: bool,
    pub(crate) forced_error: Option<ShellError>,
}

#[derive(Component, Clone, Debug)]
pub(crate) struct ShellTaskOutcome(pub(crate) Result<(), ShellError>);
