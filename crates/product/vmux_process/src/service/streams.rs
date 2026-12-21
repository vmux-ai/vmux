use tokio::sync::{broadcast, mpsc};
use vmux_api::protocol::{CommandLifecycleKind, ProcessId, ServiceMessage};

use crate::ProcessRuntime;
use crate::viewport::{ProcessCommandLifecycle, ProcessUpdate};

struct ServiceUpdate(ProcessId, ProcessUpdate);

impl From<ServiceUpdate> for ServiceMessage {
    fn from(ServiceUpdate(process_id, update): ServiceUpdate) -> Self {
        match update {
            ProcessUpdate::Viewport(patch) => Self::ViewportPatch {
                process_id,
                changed_lines: patch.changed_lines,
                cursor: patch.cursor,
                cols: patch.cols,
                rows: patch.rows,
                selection: patch.selection,
                copy_mode: patch.copy_mode,
                full: patch.full,
                first_row: patch.first_row,
                total_rows: patch.total_rows,
                alt: patch.alt,
                mouse: patch.mouse,
                evicted_total: patch.evicted_total,
            },
            ProcessUpdate::Exited { exit_code } => Self::ProcessExited {
                process_id,
                exit_code,
            },
            ProcessUpdate::Title(title) => Self::ProcessTitle { process_id, title },
            ProcessUpdate::Directory { cwd, ready } => Self::ProcessDirectory {
                process_id,
                cwd,
                ready,
            },
            ProcessUpdate::Bell => Self::Bell { process_id },
            ProcessUpdate::ClipboardWrite(text) => Self::ClipboardWrite { process_id, text },
            ProcessUpdate::CommandLifecycle(lifecycle) => Self::CommandLifecycle {
                process_id,
                kind: match lifecycle {
                    ProcessCommandLifecycle::Started => CommandLifecycleKind::Started,
                    ProcessCommandLifecycle::Ended { exit_code } => {
                        CommandLifecycleKind::Ended { exit_code }
                    }
                },
            },
            ProcessUpdate::Mode(mode) => Self::TerminalMode {
                process_id,
                mouse_capture: mode.mouse_capture,
                copy_mode: mode.copy_mode,
                alt_screen: mode.alt_screen,
                focus_reporting: mode.focus_reporting,
            },
        }
    }
}

pub(super) struct StreamBridge {
    pub(super) processes: ProcessRuntime,
    pub(super) outbound: mpsc::UnboundedSender<ServiceMessage>,
}

impl StreamBridge {
    pub(super) async fn attach(self, process_id: ProcessId) -> Option<tokio::task::JoinHandle<()>> {
        let Ok(mut updates) = self.processes.subscribe(process_id).await else {
            let _ = self.outbound.send(ServiceMessage::Error {
                message: format!("process not found: {process_id}"),
            });
            return None;
        };
        let outbound = self.outbound.clone();
        Some(tokio::spawn(async move {
            loop {
                match updates.recv().await {
                    Ok(update) => {
                        if outbound
                            .send(ServiceMessage::from(ServiceUpdate(process_id, update)))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(dropped)) => {
                        tracing::warn!(dropped, "service stream lagged; frames were dropped");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }))
    }

    pub(super) async fn subscribe_output(
        self,
        process_id: ProcessId,
    ) -> Option<tokio::task::JoinHandle<()>> {
        let Ok(mut rx) = self.processes.subscribe_output(process_id).await else {
            let _ = self.outbound.send(ServiceMessage::Error {
                message: format!("process not found: {process_id}"),
            });
            return None;
        };
        let outbound = self.outbound.clone();
        Some(tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(data) => {
                        if outbound
                            .send(ServiceMessage::ProcessOutput { process_id, data })
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(dropped)) => {
                        tracing::warn!(dropped, "process output stream lagged; chunks dropped");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }))
    }
}
