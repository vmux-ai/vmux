use std::collections::VecDeque;
use std::path::PathBuf;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(
    Component,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
)]
pub struct DialogId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DialogKind {
    OpenFile,
    SaveFile,
    Alert,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DialogPhase {
    Pending,
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogOperation {
    pub kind: DialogKind,
    pub phase: DialogPhase,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AlertKind {
    #[default]
    Info,
    Warning,
    Error,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenFileDialogRequest {
    pub id: DialogId,
    pub title: Option<String>,
    pub directory: Option<PathBuf>,
    pub filters: Vec<FileFilter>,
    pub multiple: bool,
    pub pick_directories: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingOpenFileDialog(pub(crate) OpenFileDialogRequest);

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveFileDialogRequest {
    pub id: DialogId,
    pub title: Option<String>,
    pub directory: Option<PathBuf>,
    pub default_name: Option<String>,
    pub filters: Vec<FileFilter>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingSaveFileDialog(pub(crate) SaveFileDialogRequest);

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertDialogRequest {
    pub id: DialogId,
    pub title: String,
    pub message: String,
    pub kind: AlertKind,
    pub buttons: Vec<String>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PendingAlertDialog(pub(crate) AlertDialogRequest);

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CancelDialogRequest {
    pub id: DialogId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
pub enum DialogError {
    #[error("file filter name must not be empty")]
    EmptyFilterName,
    #[error("file filter `{filter}` must specify at least one extension")]
    EmptyFilterExtensions { filter: String },
    #[error("invalid file filter extension `{extension}`")]
    InvalidFilterExtension { extension: String },
    #[error("dialog directory path must not be empty")]
    EmptyDirectory,
    #[error("file filters cannot be combined with directory picking")]
    FiltersNotAllowedForDirectories,
    #[error("save dialog default_name must be a valid file name")]
    InvalidDefaultName,
    #[error("alert dialog requires a non-empty title or message")]
    EmptyAlertContent,
    #[error("alert dialog button label must not be empty")]
    EmptyAlertButtonLabel,
    #[error("duplicate active dialog id {}", id.0)]
    DuplicateActiveId { id: DialogId },
    #[error("native macOS dialogs must run on the main thread")]
    MainThreadRequired,
    #[error("no graphical session available: {details}")]
    NoGraphicalSession { details: String },
    #[error("no native dialog backend available: {details}")]
    NoBackendAvailable { details: String },
    #[error("native {kind:?} dialogs are not supported on this platform")]
    UnsupportedPlatform { kind: DialogKind },
    #[error("{operation} failed: {message}")]
    PlatformFailed { operation: String, message: String },
    #[error("portal protocol error: {message}")]
    PortalProtocol { message: String },
    #[error("{0}")]
    Backend(String),
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDialogCompleted {
    pub id: DialogId,
    pub paths: Vec<PathBuf>,
    pub cancelled: bool,
    pub error: Option<DialogError>,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertDialogCompleted {
    pub id: DialogId,
    pub button_index: Option<usize>,
    pub cancelled: bool,
    pub error: Option<DialogError>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDialogOutcome {
    pub paths: Vec<PathBuf>,
    pub cancelled: bool,
    pub error: Option<DialogError>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertDialogOutcome {
    pub button_index: Option<usize>,
    pub cancelled: bool,
    pub error: Option<DialogError>,
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DialogBackend {
    #[default]
    Native,
    Test,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogTestBackend {
    pub defer_execution: bool,
    pub open_responses: VecDeque<FileDialogOutcome>,
    pub save_responses: VecDeque<FileDialogOutcome>,
    pub alert_responses: VecDeque<AlertDialogOutcome>,
    pub recorded_open: Vec<OpenFileDialogRequest>,
    pub recorded_save: Vec<SaveFileDialogRequest>,
    pub recorded_alerts: Vec<AlertDialogRequest>,
}

impl TryFrom<&FileFilter> for FileFilter {
    type Error = DialogError;

    fn try_from(filter: &FileFilter) -> Result<Self, Self::Error> {
        let name = filter.name.trim();
        if name.is_empty() {
            return Err(DialogError::EmptyFilterName);
        }
        if filter.extensions.is_empty() {
            return Err(DialogError::EmptyFilterExtensions {
                filter: name.to_string(),
            });
        }
        let mut extensions = Vec::with_capacity(filter.extensions.len());
        for raw in &filter.extensions {
            let trimmed = raw.trim().trim_start_matches('.');
            if trimmed.is_empty()
                || trimmed.contains('/')
                || trimmed.contains('\\')
                || trimmed.contains('*')
            {
                return Err(DialogError::InvalidFilterExtension {
                    extension: raw.clone(),
                });
            }
            extensions.push(trimmed.to_string());
        }
        Ok(Self {
            name: name.to_string(),
            extensions,
        })
    }
}

impl TryFrom<&OpenFileDialogRequest> for OpenFileDialogRequest {
    type Error = DialogError;

    fn try_from(request: &OpenFileDialogRequest) -> Result<Self, Self::Error> {
        if let Some(directory) = &request.directory
            && directory.as_os_str().is_empty()
        {
            return Err(DialogError::EmptyDirectory);
        }
        if request.pick_directories && !request.filters.is_empty() {
            return Err(DialogError::FiltersNotAllowedForDirectories);
        }
        let mut filters = Vec::with_capacity(request.filters.len());
        for filter in &request.filters {
            filters.push(FileFilter::try_from(filter)?);
        }
        let title = request
            .title
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        Ok(Self {
            id: request.id,
            title,
            directory: request.directory.clone(),
            filters,
            multiple: request.multiple,
            pick_directories: request.pick_directories,
        })
    }
}

impl TryFrom<&SaveFileDialogRequest> for SaveFileDialogRequest {
    type Error = DialogError;

    fn try_from(request: &SaveFileDialogRequest) -> Result<Self, Self::Error> {
        if let Some(directory) = &request.directory
            && directory.as_os_str().is_empty()
        {
            return Err(DialogError::EmptyDirectory);
        }
        let default_name = match &request.default_name {
            Some(name) => {
                let trimmed = name.trim();
                if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') {
                    return Err(DialogError::InvalidDefaultName);
                }
                Some(trimmed.to_string())
            }
            None => None,
        };
        let mut filters = Vec::with_capacity(request.filters.len());
        for filter in &request.filters {
            filters.push(FileFilter::try_from(filter)?);
        }
        let title = request
            .title
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        Ok(Self {
            id: request.id,
            title,
            directory: request.directory.clone(),
            default_name,
            filters,
        })
    }
}

impl TryFrom<&AlertDialogRequest> for AlertDialogRequest {
    type Error = DialogError;

    fn try_from(request: &AlertDialogRequest) -> Result<Self, Self::Error> {
        let title = request.title.trim();
        let message = request.message.trim();
        if title.is_empty() && message.is_empty() {
            return Err(DialogError::EmptyAlertContent);
        }
        let mut buttons = Vec::with_capacity(request.buttons.len());
        for button in &request.buttons {
            let trimmed = button.trim();
            if trimmed.is_empty() {
                return Err(DialogError::EmptyAlertButtonLabel);
            }
            buttons.push(trimmed.to_string());
        }
        Ok(Self {
            id: request.id,
            title: title.to_string(),
            message: message.to_string(),
            kind: request.kind,
            buttons,
        })
    }
}
