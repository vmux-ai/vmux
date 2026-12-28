use std::io::{self, ErrorKind};
use std::path::PathBuf;

use bevy_ecs::component::Component;
use bevy_ecs::message::Message;
use bevy_ecs::resource::Resource;
use serde::{Deserialize, Serialize};

use super::codec::CodecError;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartEnvConfig {
    pub default_root: Option<PathBuf>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartConfig {
    pub app_id: String,
    pub display_name: String,
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub hidden: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AutostartState {
    #[default]
    Unknown,
    Disabled,
    Enabled,
    RequiresApproval,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum AutostartError {
    #[error(transparent)]
    Codec(#[from] CodecError),
    #[error("autostart directory backend requires a root path")]
    MissingDirectoryRoot,
    #[error("required environment variable {name} is not set")]
    MissingEnvironment { name: String },
    #[error("autostart is unsupported on this platform")]
    UnsupportedPlatform,
    #[error("permission denied during autostart {operation}: {message}")]
    PermissionDenied { operation: String, message: String },
    #[error("autostart {operation} I/O failed: {message}")]
    Io { operation: String, message: String },
    #[error("autostart registry command failed: {message}")]
    RegistryFailed { message: String },
    #[error("{0}")]
    Backend(String),
}

impl From<(&'static str, io::Error)> for AutostartError {
    fn from((operation, error): (&'static str, io::Error)) -> Self {
        let operation = operation.to_string();
        let message = error.to_string();
        if error.kind() == ErrorKind::PermissionDenied {
            Self::PermissionDenied { operation, message }
        } else {
            Self::Io { operation, message }
        }
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartStatus {
    pub state: AutostartState,
    pub last_error: Option<AutostartError>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AutostartBackendKind {
    #[default]
    Native,
    Directory,
    Memory,
}

#[derive(Resource, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartBackend {
    pub kind: AutostartBackendKind,
    pub root: Option<PathBuf>,
    pub memory_state: AutostartState,
    pub forced_error: Option<AutostartError>,
}

impl Default for AutostartBackend {
    fn default() -> Self {
        Self {
            kind: AutostartBackendKind::Native,
            root: None,
            memory_state: AutostartState::Disabled,
            forced_error: None,
        }
    }
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnableAutostartRequest;

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisableAutostartRequest;

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueryAutostartRequest;

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutostartChanged {
    pub state: AutostartState,
    pub error: Option<AutostartError>,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecondInstanceArgsReceived {
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}
