use serde::{Deserialize, Serialize};

use super::portal::LinuxCommandSpec;
use crate::dialog::model::{
    AlertDialogOutcome, AlertDialogRequest, AlertKind, DialogError, OpenFileDialogRequest,
    SaveFileDialogRequest,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxZenityOpenCommand(pub(crate) LinuxCommandSpec);

impl From<&OpenFileDialogRequest> for LinuxZenityOpenCommand {
    fn from(request: &OpenFileDialogRequest) -> Self {
        let mut args = vec!["--file-selection".to_string()];
        if let Some(title) = &request.title {
            args.push(format!("--title={title}"));
        }
        if request.pick_directories {
            args.push("--directory".to_string());
        }
        if request.multiple {
            args.push("--multiple".to_string());
            args.push("--separator=\n".to_string());
        }
        if let Some(dir) = &request.directory {
            let mut text = dir.to_string_lossy().into_owned();
            if !text.ends_with('/') {
                text.push('/');
            }
            args.push(format!("--filename={text}"));
        }
        for filter in &request.filters {
            let globs: Vec<String> = filter
                .extensions
                .iter()
                .map(|ext| format!("*.{}", ext.trim().trim_start_matches('.')))
                .collect();
            if !globs.is_empty() {
                args.push(format!(
                    "--file-filter={} | {}",
                    filter.name.trim(),
                    globs.join(" ")
                ));
            }
        }
        Self(LinuxCommandSpec {
            program: "zenity".to_string(),
            args,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxZenitySaveCommand(pub(crate) LinuxCommandSpec);

impl From<&SaveFileDialogRequest> for LinuxZenitySaveCommand {
    fn from(request: &SaveFileDialogRequest) -> Self {
        let mut args = vec![
            "--file-selection".to_string(),
            "--save".to_string(),
            "--confirm-overwrite".to_string(),
        ];
        if let Some(title) = &request.title {
            args.push(format!("--title={title}"));
        }
        let filename = match (&request.directory, &request.default_name) {
            (Some(dir), Some(name)) => {
                let base = dir.to_string_lossy();
                let joined = if base.is_empty() {
                    name.clone()
                } else if base.ends_with('/') {
                    format!("{base}{name}")
                } else {
                    format!("{base}/{name}")
                };
                Some(joined)
            }
            (Some(dir), None) => {
                let mut text = dir.to_string_lossy().into_owned();
                if !text.ends_with('/') {
                    text.push('/');
                }
                Some(text)
            }
            (None, Some(name)) => Some(name.clone()),
            (None, None) => None,
        };
        if let Some(path) = filename {
            args.push(format!("--filename={path}"));
        }
        for filter in &request.filters {
            let globs: Vec<String> = filter
                .extensions
                .iter()
                .map(|ext| format!("*.{}", ext.trim().trim_start_matches('.')))
                .collect();
            if !globs.is_empty() {
                args.push(format!(
                    "--file-filter={} | {}",
                    filter.name.trim(),
                    globs.join(" ")
                ));
            }
        }
        Self(LinuxCommandSpec {
            program: "zenity".to_string(),
            args,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxZenityAlertCommand(pub(crate) LinuxCommandSpec);

impl From<&AlertDialogRequest> for LinuxZenityAlertCommand {
    fn from(request: &AlertDialogRequest) -> Self {
        let mut args = Vec::new();
        if request.buttons.len() <= 1 {
            let mode = match request.kind {
                AlertKind::Info => "--info",
                AlertKind::Warning => "--warning",
                AlertKind::Error => "--error",
            };
            args.push(mode.to_string());
            if let Some(ok) = request.buttons.first() {
                args.push(format!("--ok-label={ok}"));
            }
        } else {
            args.push("--question".to_string());
            args.push(format!("--ok-label={}", request.buttons[0]));
            args.push(format!("--cancel-label={}", request.buttons[1]));
            for extra in request.buttons.iter().skip(2) {
                args.push(format!("--extra-button={extra}"));
            }
        }
        args.push(format!("--title={}", request.title));
        args.push(format!("--text={}", request.message));
        Self(LinuxCommandSpec {
            program: "zenity".to_string(),
            args,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxKdialogOpenCommand(pub(crate) LinuxCommandSpec);

impl From<&OpenFileDialogRequest> for LinuxKdialogOpenCommand {
    fn from(request: &OpenFileDialogRequest) -> Self {
        let mut args = Vec::new();
        if let Some(title) = &request.title {
            args.push("--title".to_string());
            args.push(title.clone());
        }
        if request.pick_directories {
            args.push("--getexistingdirectory".to_string());
        } else {
            args.push("--getopenfilename".to_string());
            if request.multiple {
                args.push("--multiple".to_string());
                args.push("--separate-output".to_string());
            }
        }
        args.push(
            request
                .directory
                .as_ref()
                .map(|dir| dir.to_string_lossy().into_owned())
                .unwrap_or_else(|| ".".to_string()),
        );
        if !request.pick_directories && !request.filters.is_empty() {
            let parts: Vec<String> = request
                .filters
                .iter()
                .filter_map(|filter| {
                    let globs: Vec<String> = filter
                        .extensions
                        .iter()
                        .map(|ext| format!("*.{}", ext.trim().trim_start_matches('.')))
                        .collect();
                    if globs.is_empty() {
                        None
                    } else {
                        Some(format!("{}|{}", globs.join(" "), filter.name.trim()))
                    }
                })
                .collect();
            if !parts.is_empty() {
                args.push(parts.join("\n"));
            }
        }
        Self(LinuxCommandSpec {
            program: "kdialog".to_string(),
            args,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxKdialogSaveCommand(pub(crate) LinuxCommandSpec);

impl From<&SaveFileDialogRequest> for LinuxKdialogSaveCommand {
    fn from(request: &SaveFileDialogRequest) -> Self {
        let mut args = Vec::new();
        if let Some(title) = &request.title {
            args.push("--title".to_string());
            args.push(title.clone());
        }
        args.push("--getsavefilename".to_string());
        let initial = match (&request.directory, &request.default_name) {
            (Some(dir), Some(name)) => {
                let base = dir.to_string_lossy();
                if base.is_empty() {
                    name.clone()
                } else if base.ends_with('/') {
                    format!("{base}{name}")
                } else {
                    format!("{base}/{name}")
                }
            }
            (Some(dir), None) => dir.to_string_lossy().into_owned(),
            (None, Some(name)) => name.clone(),
            (None, None) => ".".to_string(),
        };
        args.push(initial);
        if !request.filters.is_empty() {
            let parts: Vec<String> = request
                .filters
                .iter()
                .filter_map(|filter| {
                    let globs: Vec<String> = filter
                        .extensions
                        .iter()
                        .map(|ext| format!("*.{}", ext.trim().trim_start_matches('.')))
                        .collect();
                    if globs.is_empty() {
                        None
                    } else {
                        Some(format!("{}|{}", globs.join(" "), filter.name.trim()))
                    }
                })
                .collect();
            if !parts.is_empty() {
                args.push(parts.join("\n"));
            }
        }
        Self(LinuxCommandSpec {
            program: "kdialog".to_string(),
            args,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxKdialogAlertCommand(pub(crate) LinuxCommandSpec);

impl From<&AlertDialogRequest> for LinuxKdialogAlertCommand {
    fn from(request: &AlertDialogRequest) -> Self {
        let mut args = vec!["--title".to_string(), request.title.clone()];
        match request.buttons.len() {
            0 | 1 => {
                let flag = match request.kind {
                    AlertKind::Info => "--msgbox",
                    AlertKind::Warning => "--sorry",
                    AlertKind::Error => "--error",
                };
                args.push(flag.to_string());
                args.push(request.message.clone());
            }
            2 => {
                args.push("--yesno".to_string());
                args.push(request.message.clone());
                args.push("--yes-label".to_string());
                args.push(request.buttons[0].clone());
                args.push("--no-label".to_string());
                args.push(request.buttons[1].clone());
            }
            _ => {
                args.push("--yesnocancel".to_string());
                args.push(request.message.clone());
                args.push("--yes-label".to_string());
                args.push(request.buttons[0].clone());
                args.push("--no-label".to_string());
                args.push(request.buttons[1].clone());
                args.push("--cancel-label".to_string());
                args.push(request.buttons[2].clone());
            }
        }
        Self(LinuxCommandSpec {
            program: "kdialog".to_string(),
            args,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum LinuxAlertTool {
    Zenity,
    Kdialog,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinuxAlertExit {
    pub(crate) tool: LinuxAlertTool,
    pub(crate) exit_code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) buttons: Vec<String>,
}

impl From<LinuxAlertExit> for AlertDialogOutcome {
    fn from(result: LinuxAlertExit) -> Self {
        let trimmed = result.stdout.trim();
        if result.tool == LinuxAlertTool::Zenity
            && !trimmed.is_empty()
            && let Some(index) = result
                .buttons
                .iter()
                .enumerate()
                .skip(2)
                .find_map(|(idx, label)| (label == trimmed).then_some(idx))
        {
            return Self {
                button_index: Some(index),
                cancelled: false,
                error: None,
            };
        }
        match (result.tool, result.exit_code, result.buttons.len()) {
            (_, Some(0), _) => Self {
                button_index: Some(0),
                cancelled: false,
                error: None,
            },
            (LinuxAlertTool::Zenity, Some(1), count) if count >= 2 => Self {
                button_index: Some(1),
                cancelled: false,
                error: None,
            },
            (LinuxAlertTool::Kdialog, Some(1), count) if count >= 2 => Self {
                button_index: Some(1),
                cancelled: false,
                error: None,
            },
            (LinuxAlertTool::Kdialog, Some(2), count) if count >= 3 => Self {
                button_index: Some(2),
                cancelled: false,
                error: None,
            },
            (_, Some(1) | Some(2) | Some(5), _) => Self {
                button_index: None,
                cancelled: true,
                error: None,
            },
            (_, code, _) => Self {
                button_index: None,
                cancelled: false,
                error: Some(DialogError::PlatformFailed {
                    operation: "Linux alert tool".to_string(),
                    message: format!("exited with status {code:?}"),
                }),
            },
        }
    }
}
