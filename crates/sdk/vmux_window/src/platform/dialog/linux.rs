use std::env;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio, id};

use super::linux_codec::{
    LinuxAlertExit, LinuxAlertTool, LinuxCommandSpec, LinuxKdialogAlertCommand,
    LinuxKdialogOpenCommand, LinuxKdialogSaveCommand, LinuxPortalHandlePath,
    LinuxPortalOpenCommand, LinuxPortalResponse, LinuxPortalSaveCommand, LinuxUriList,
    LinuxZenityAlertCommand, LinuxZenityOpenCommand, LinuxZenitySaveCommand,
};
use super::{NativeAlertDialogOutcome, NativeFileDialogOutcome};
use crate::dialog::model::{
    AlertDialogOutcome, AlertDialogRequest, DialogError, FileDialogOutcome, OpenFileDialogRequest,
    SaveFileDialogRequest,
};

#[derive(Clone, Copy)]
struct LinuxDisplaySession {
    active: bool,
}

impl Default for LinuxDisplaySession {
    fn default() -> Self {
        let mut active = false;
        for (key, value) in env::vars_os() {
            if (key == "WAYLAND_DISPLAY" || key == "DISPLAY") && !value.is_empty() {
                active = true;
                break;
            }
        }
        Self { active }
    }
}

struct LinuxPortalExecution(Option<FileDialogOutcome>);

impl From<&LinuxCommandSpec> for LinuxPortalExecution {
    fn from(portal_cmd: &LinuxCommandSpec) -> Self {
        let Ok(mut monitor) = Command::new("gdbus")
            .args([
                "monitor",
                "--session",
                "--dest",
                "org.freedesktop.portal.Desktop",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        else {
            return Self(None);
        };

        let mut outcome = None;
        if let Ok(output) = Command::new(&portal_cmd.program)
            .args(&portal_cmd.args)
            .output()
            && output.status.success()
            && let Ok(handle) =
                LinuxPortalHandlePath::try_from(String::from_utf8_lossy(&output.stdout).as_ref())
            && let Some(stdout) = monitor.stdout.take()
        {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            while let Ok(read) = reader.read_line(&mut line) {
                if read == 0 {
                    break;
                }
                if line.contains(&handle.0)
                    && let Ok(response) = LinuxPortalResponse::try_from(line.as_str())
                {
                    outcome = Some(response.0);
                    break;
                }
                line.clear();
            }
        }
        let _ = monitor.kill();
        let _ = monitor.wait();
        Self(outcome)
    }
}

struct LinuxFallbackFileDialog(Option<FileDialogOutcome>);

impl From<&[LinuxCommandSpec]> for LinuxFallbackFileDialog {
    fn from(candidates: &[LinuxCommandSpec]) -> Self {
        for spec in candidates {
            if let Ok(output) = Command::new(&spec.program).args(&spec.args).output() {
                if output.status.success() {
                    let stdout = String::from_utf8_lossy(&output.stdout);
                    return Self(Some(FileDialogOutcome {
                        paths: LinuxUriList::from(stdout.as_ref()).0,
                        cancelled: false,
                        error: None,
                    }));
                }
                if matches!(output.status.code(), Some(1) | Some(5)) {
                    return Self(Some(FileDialogOutcome {
                        paths: Vec::new(),
                        cancelled: true,
                        error: None,
                    }));
                }
            }
        }
        Self(None)
    }
}

impl From<&OpenFileDialogRequest> for NativeFileDialogOutcome {
    fn from(request: &OpenFileDialogRequest) -> Self {
        if !LinuxDisplaySession::default().active {
            return Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::NoGraphicalSession {
                    details: "WAYLAND_DISPLAY and DISPLAY are unset".to_string(),
                }),
            });
        }

        let token = format!("vmux_open_{}_{}", id(), request.id.0);
        let portal_cmd = LinuxPortalOpenCommand::from((request, token.as_str())).0;
        if let Some(outcome) = LinuxPortalExecution::from(&portal_cmd).0 {
            return Self(outcome);
        }

        let candidates = [
            LinuxZenityOpenCommand::from(request).0,
            LinuxKdialogOpenCommand::from(request).0,
        ];
        if let Some(outcome) = LinuxFallbackFileDialog::from(candidates.as_slice()).0 {
            return Self(outcome);
        }

        Self(FileDialogOutcome {
            paths: Vec::new(),
            cancelled: false,
            error: Some(DialogError::NoBackendAvailable {
                details: "tried XDG Desktop Portal, zenity, kdialog".to_string(),
            }),
        })
    }
}

impl From<&SaveFileDialogRequest> for NativeFileDialogOutcome {
    fn from(request: &SaveFileDialogRequest) -> Self {
        if !LinuxDisplaySession::default().active {
            return Self(FileDialogOutcome {
                paths: Vec::new(),
                cancelled: false,
                error: Some(DialogError::NoGraphicalSession {
                    details: "WAYLAND_DISPLAY and DISPLAY are unset".to_string(),
                }),
            });
        }

        let token = format!("vmux_save_{}_{}", id(), request.id.0);
        let portal_cmd = LinuxPortalSaveCommand::from((request, token.as_str())).0;
        if let Some(outcome) = LinuxPortalExecution::from(&portal_cmd).0 {
            return Self(outcome);
        }

        let candidates = [
            LinuxZenitySaveCommand::from(request).0,
            LinuxKdialogSaveCommand::from(request).0,
        ];
        if let Some(outcome) = LinuxFallbackFileDialog::from(candidates.as_slice()).0 {
            return Self(outcome);
        }

        Self(FileDialogOutcome {
            paths: Vec::new(),
            cancelled: false,
            error: Some(DialogError::NoBackendAvailable {
                details: "tried XDG Desktop Portal, zenity, kdialog".to_string(),
            }),
        })
    }
}

impl From<&AlertDialogRequest> for NativeAlertDialogOutcome {
    fn from(request: &AlertDialogRequest) -> Self {
        if !LinuxDisplaySession::default().active {
            return Self(AlertDialogOutcome {
                button_index: None,
                cancelled: false,
                error: Some(DialogError::NoGraphicalSession {
                    details: "WAYLAND_DISPLAY and DISPLAY are unset".to_string(),
                }),
            });
        }

        let candidates = [
            (
                LinuxAlertTool::Zenity,
                LinuxZenityAlertCommand::from(request).0,
            ),
            (
                LinuxAlertTool::Kdialog,
                LinuxKdialogAlertCommand::from(request).0,
            ),
        ];
        for (tool, spec) in candidates {
            if let Ok(output) = Command::new(&spec.program).args(&spec.args).output() {
                return Self(AlertDialogOutcome::from(LinuxAlertExit {
                    tool,
                    exit_code: output.status.code(),
                    stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
                    buttons: request.buttons.clone(),
                }));
            }
        }

        Self(AlertDialogOutcome {
            button_index: None,
            cancelled: false,
            error: Some(DialogError::NoBackendAvailable {
                details: "install zenity or kdialog".to_string(),
            }),
        })
    }
}
