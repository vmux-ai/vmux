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

#[derive(Message, Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenFileDialogRequest {
    pub id: DialogId,
    pub title: Option<String>,
    pub directory: Option<PathBuf>,
    pub filters: Vec<FileFilter>,
    pub multiple: bool,
    pub pick_directories: bool,
}

#[derive(Message, Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveFileDialogRequest {
    pub id: DialogId,
    pub title: Option<String>,
    pub directory: Option<PathBuf>,
    pub default_name: Option<String>,
    pub filters: Vec<FileFilter>,
}

#[derive(Message, Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertDialogRequest {
    pub id: DialogId,
    pub title: String,
    pub message: String,
    pub kind: AlertKind,
    pub buttons: Vec<String>,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CancelDialogRequest {
    pub id: DialogId,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDialogCompleted {
    pub id: DialogId,
    pub paths: Vec<PathBuf>,
    pub cancelled: bool,
    pub error: Option<String>,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertDialogCompleted {
    pub id: DialogId,
    pub button_index: Option<usize>,
    pub cancelled: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDialogOutcome {
    pub paths: Vec<PathBuf>,
    pub cancelled: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlertDialogOutcome {
    pub button_index: Option<usize>,
    pub cancelled: bool,
    pub error: Option<String>,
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
    type Error = String;

    fn try_from(filter: &FileFilter) -> Result<Self, Self::Error> {
        let name = filter.name.trim();
        if name.is_empty() {
            return Err("file filter name must not be empty".to_string());
        }
        if filter.extensions.is_empty() {
            return Err(format!(
                "file filter `{name}` must specify at least one extension"
            ));
        }
        let mut extensions = Vec::with_capacity(filter.extensions.len());
        for raw in &filter.extensions {
            let trimmed = raw.trim().trim_start_matches('.');
            if trimmed.is_empty()
                || trimmed.contains('/')
                || trimmed.contains('\\')
                || trimmed.contains('*')
            {
                return Err(format!("invalid file filter extension `{raw}`"));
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
    type Error = String;

    fn try_from(request: &OpenFileDialogRequest) -> Result<Self, Self::Error> {
        if let Some(directory) = &request.directory
            && directory.as_os_str().is_empty()
        {
            return Err("dialog directory path must not be empty".to_string());
        }
        if request.pick_directories && !request.filters.is_empty() {
            return Err("file filters cannot be combined with directory picking".to_string());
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
    type Error = String;

    fn try_from(request: &SaveFileDialogRequest) -> Result<Self, Self::Error> {
        if let Some(directory) = &request.directory
            && directory.as_os_str().is_empty()
        {
            return Err("dialog directory path must not be empty".to_string());
        }
        let default_name = match &request.default_name {
            Some(name) => {
                let trimmed = name.trim();
                if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') {
                    return Err("save dialog default_name must be a valid file name".to_string());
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
    type Error = String;

    fn try_from(request: &AlertDialogRequest) -> Result<Self, Self::Error> {
        let title = request.title.trim();
        let message = request.message.trim();
        if title.is_empty() && message.is_empty() {
            return Err("alert dialog requires a non-empty title or message".to_string());
        }
        let mut buttons = Vec::with_capacity(request.buttons.len());
        for button in &request.buttons {
            let trimmed = button.trim();
            if trimmed.is_empty() {
                return Err("alert dialog button label must not be empty".to_string());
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
