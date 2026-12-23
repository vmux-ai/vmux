use std::path::Path;

use tokio::sync::mpsc;
use vmux_api::protocol::{ClientMessage, ProcessId, ServiceMessage};

use crate::ProcessRuntime;
use crate::platform::{Platform, ProcessPlatform};

pub(super) struct InputDispatch {
    pub(super) processes: ProcessRuntime,
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl InputDispatch {
    pub(super) async fn dispatch(self, message: ClientMessage) -> Result<(), ClientMessage> {
        match message {
            ClientMessage::ProcessInput { process_id, data } => {
                let _ = self.processes.input(process_id, data).await;
            }
            ClientMessage::MouseWheel {
                process_id,
                up,
                col,
                row,
                modifiers,
            } => {
                let _ = self
                    .processes
                    .mouse_wheel(process_id, up, col, row, modifiers)
                    .await;
            }
            ClientMessage::ScrollWindow {
                process_id,
                top_row,
                follow,
            } => {
                let _ = self
                    .processes
                    .scroll_window(process_id, top_row, follow)
                    .await;
            }
            ClientMessage::ResizeProcess {
                process_id,
                cols,
                rows,
            } => {
                let _ = self
                    .processes
                    .resize(process_id, cols.clamp(1, 1000), rows.clamp(1, 500))
                    .await;
            }
            ClientMessage::ListProcesses => {
                let _ = self.outbound.send(ServiceMessage::ProcessList {
                    processes: self.processes.list().await.unwrap_or_default(),
                });
            }
            ClientMessage::RequestSnapshot { process_id } => {
                let response = match self.processes.snapshot(process_id).await {
                    Ok(snapshot) => ServiceMessage::Snapshot {
                        process_id,
                        lines: snapshot.lines,
                        cursor: snapshot.cursor,
                        cols: snapshot.cols,
                        rows: snapshot.rows,
                    },
                    Err(_) => ServiceMessage::Error {
                        message: format!("process not found: {process_id}"),
                    },
                };
                let _ = self.outbound.send(response);
            }
            other => {
                return SelectionDispatch {
                    processes: self.processes,
                    outbound: self.outbound,
                }
                .dispatch(other)
                .await;
            }
        }
        Ok(())
    }
}

struct SelectionDispatch {
    processes: ProcessRuntime,
    outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl SelectionDispatch {
    async fn dispatch(self, message: ClientMessage) -> Result<(), ClientMessage> {
        match message {
            ClientMessage::SetSelection { process_id, range } => {
                let _ = self.processes.set_selection(process_id, range).await;
            }
            ClientMessage::ExtendSelectionTo {
                process_id,
                col,
                row,
            } => {
                let _ = self.processes.extend_selection(process_id, col, row).await;
            }
            ClientMessage::SelectWordAt {
                process_id,
                col,
                row,
            } => {
                let _ = self.processes.select_word(process_id, col, row).await;
            }
            ClientMessage::SelectLineAt { process_id, row } => {
                let _ = self.processes.select_line(process_id, row).await;
            }
            ClientMessage::GetSelectionText { process_id } => {
                let _ = self.outbound.send(ServiceMessage::SelectionText {
                    process_id,
                    text: self
                        .processes
                        .selection_text(process_id)
                        .await
                        .unwrap_or_default(),
                });
            }
            ClientMessage::EnterCopyMode { process_id } => {
                let _ = self.processes.enter_copy_mode(process_id).await;
            }
            ClientMessage::ExitCopyMode { process_id } => {
                let _ = self.processes.exit_copy_mode(process_id).await;
            }
            ClientMessage::CopyModeKey { process_id, key } => {
                if let Ok(Some(text)) = self.processes.copy_mode_key(process_id, key).await {
                    let _ = self
                        .outbound
                        .send(ServiceMessage::SelectionText { process_id, text });
                }
            }
            other => return Err(other),
        }
        Ok(())
    }
}

pub(super) struct DirectoryListing {
    pub(super) processes: ProcessRuntime,
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl DirectoryListing {
    pub(super) fn spawn(
        self,
        process_id: ProcessId,
        cwd: String,
        path: String,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let result = self.read(process_id, &cwd, &path).await;
            let (directories, error) = match result {
                Ok(directories) => (directories, None),
                Err(error) => (Vec::new(), Some(error)),
            };
            let _ = self.outbound.send(ServiceMessage::ProcessDirectories {
                process_id,
                cwd,
                path,
                directories,
                error,
            });
        })
    }

    async fn read(
        &self,
        process_id: ProcessId,
        cwd: &str,
        path: &str,
    ) -> Result<Vec<String>, String> {
        let current = self
            .processes
            .list()
            .await
            .map_err(|error| error.to_string())?;
        if !current
            .iter()
            .any(|process| process.id == process_id && process.cwd == cwd)
        {
            return Err("terminal directory has changed".to_string());
        }
        let root = Path::new(path);
        if !root.is_absolute() {
            return Err("terminal directory is not absolute".into());
        }
        Platform::list_child_directories(root.to_path_buf()).await
    }
}
