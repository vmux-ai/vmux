use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use vmux_api::protocol::{CommandLifecycleKind, ProcessId, ServiceMessage};

use crate::viewport::{CommandLifecycle, Update};
use crate::{Runtime, RuntimeCall};

struct ServiceUpdate(ProcessId, Update);

impl From<ServiceUpdate> for ServiceMessage {
    fn from(ServiceUpdate(process_id, update): ServiceUpdate) -> Self {
        match update {
            Update::Viewport(patch) => Self::ViewportPatch {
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
            Update::Exited { exit_code } => Self::ProcessExited {
                process_id,
                exit_code,
            },
            Update::Title(title) => Self::ProcessTitle { process_id, title },
            Update::Directory { cwd, ready } => Self::ProcessDirectory {
                process_id,
                cwd,
                ready,
            },
            Update::Bell => Self::Bell { process_id },
            Update::ClipboardWrite(text) => Self::ClipboardWrite { process_id, text },
            Update::CommandLifecycle(lifecycle) => Self::CommandLifecycle {
                process_id,
                kind: match lifecycle {
                    CommandLifecycle::Started => CommandLifecycleKind::Started,
                    CommandLifecycle::Ended { exit_code } => {
                        CommandLifecycleKind::Ended { exit_code }
                    }
                },
            },
            Update::Mode(mode) => Self::TerminalMode {
                process_id,
                mouse_capture: mode.mouse_capture,
                copy_mode: mode.copy_mode,
                alt_screen: mode.alt_screen,
                focus_reporting: mode.focus_reporting,
            },
        }
    }
}

pub(super) struct StreamBridge(Pin<Box<dyn Future<Output = Option<JoinHandle<()>>> + Send>>);

impl Future for StreamBridge {
    type Output = Option<JoinHandle<()>>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().0.as_mut().poll(cx)
    }
}

impl From<(Runtime, mpsc::UnboundedSender<ServiceMessage>, ProcessId)> for StreamBridge {
    fn from(
        (processes, outbound, process_id): (
            Runtime,
            mpsc::UnboundedSender<ServiceMessage>,
            ProcessId,
        ),
    ) -> Self {
        Self(Box::pin(async move {
            let Ok(mut updates) =
                RuntimeCall::<broadcast::Receiver<Update>>::from((&processes, process_id)).await
            else {
                let _ = outbound.send(ServiceMessage::Error {
                    message: format!("process not found: {process_id}"),
                });
                return None;
            };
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
                        Err(RecvError::Lagged(dropped)) => {
                            tracing::warn!(dropped, "service stream lagged; frames were dropped");
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
            }))
        }))
    }
}

impl
    From<(
        Runtime,
        mpsc::UnboundedSender<ServiceMessage>,
        ProcessId,
        (),
    )> for StreamBridge
{
    fn from(
        (processes, outbound, process_id, ()): (
            Runtime,
            mpsc::UnboundedSender<ServiceMessage>,
            ProcessId,
            (),
        ),
    ) -> Self {
        Self(Box::pin(async move {
            let Ok(mut rx) =
                RuntimeCall::<broadcast::Receiver<Vec<u8>>>::from((&processes, process_id)).await
            else {
                let _ = outbound.send(ServiceMessage::Error {
                    message: format!("process not found: {process_id}"),
                });
                return None;
            };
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
                        Err(RecvError::Lagged(dropped)) => {
                            tracing::warn!(dropped, "process output stream lagged; chunks dropped");
                        }
                        Err(RecvError::Closed) => break,
                    }
                }
            }))
        }))
    }
}
