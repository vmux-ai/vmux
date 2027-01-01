use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use vmux_api::protocol::{ClientMessage, ProcessId, ProcessInfo, ServiceMessage};

use crate::platform::ChildDirectoriesFuture;
use crate::{
    EnterCopyMode, ExitCopyMode, ExtendSelection, ResizeProcess, Runtime, RuntimeCall, SelectWord,
    SelectionText, Snapshot,
};

pub(super) struct InputDispatch(Pin<Box<dyn Future<Output = Result<(), ClientMessage>> + Send>>);

impl Future for InputDispatch {
    type Output = Result<(), ClientMessage>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().0.as_mut().poll(cx)
    }
}

impl
    From<(
        Runtime,
        mpsc::UnboundedSender<ServiceMessage>,
        ClientMessage,
    )> for InputDispatch
{
    fn from(
        (processes, outbound, message): (
            Runtime,
            mpsc::UnboundedSender<ServiceMessage>,
            ClientMessage,
        ),
    ) -> Self {
        Self(Box::pin(async move {
            match message {
                ClientMessage::ProcessInput { process_id, data } => {
                    let _ = RuntimeCall::from((&processes, process_id, data)).await;
                }
                ClientMessage::MouseWheel {
                    process_id,
                    up,
                    col,
                    row,
                    modifiers,
                } => {
                    let _ =
                        RuntimeCall::from((&processes, process_id, up, col, row, modifiers)).await;
                }
                ClientMessage::ScrollWindow {
                    process_id,
                    top_row,
                    follow,
                } => {
                    let _ = RuntimeCall::from((&processes, process_id, top_row, follow)).await;
                }
                ClientMessage::ResizeProcess {
                    process_id,
                    cols,
                    rows,
                } => {
                    let _ = RuntimeCall::from((
                        &processes,
                        ResizeProcess {
                            process_id,
                            cols: cols.clamp(1, 1000),
                            rows: rows.clamp(1, 500),
                        },
                    ))
                    .await;
                }
                ClientMessage::ListProcesses => {
                    let _ = outbound.send(ServiceMessage::ProcessList {
                        processes: RuntimeCall::from(&processes).await.unwrap_or_default(),
                    });
                }
                ClientMessage::RequestSnapshot { process_id } => {
                    let response =
                        match RuntimeCall::<Snapshot>::from((&processes, process_id)).await {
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
                    let _ = outbound.send(response);
                }
                other => return SelectionDispatch::from((processes, outbound, other)).await,
            }
            Ok(())
        }))
    }
}

struct SelectionDispatch(Pin<Box<dyn Future<Output = Result<(), ClientMessage>> + Send>>);

impl Future for SelectionDispatch {
    type Output = Result<(), ClientMessage>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.get_mut().0.as_mut().poll(cx)
    }
}

impl
    From<(
        Runtime,
        mpsc::UnboundedSender<ServiceMessage>,
        ClientMessage,
    )> for SelectionDispatch
{
    fn from(
        (processes, outbound, message): (
            Runtime,
            mpsc::UnboundedSender<ServiceMessage>,
            ClientMessage,
        ),
    ) -> Self {
        Self(Box::pin(async move {
            match message {
                ClientMessage::SetSelection { process_id, range } => {
                    let _ = RuntimeCall::from((&processes, process_id, range)).await;
                }
                ClientMessage::ExtendSelectionTo {
                    process_id,
                    col,
                    row,
                } => {
                    let _ = RuntimeCall::from((
                        &processes,
                        ExtendSelection {
                            process_id,
                            col,
                            row,
                        },
                    ))
                    .await;
                }
                ClientMessage::SelectWordAt {
                    process_id,
                    col,
                    row,
                } => {
                    let _ = RuntimeCall::from((
                        &processes,
                        SelectWord {
                            process_id,
                            col,
                            row,
                        },
                    ))
                    .await;
                }
                ClientMessage::SelectLineAt { process_id, row } => {
                    let _ = RuntimeCall::from((&processes, process_id, row)).await;
                }
                ClientMessage::GetSelectionText { process_id } => {
                    let _ = outbound.send(ServiceMessage::SelectionText {
                        process_id,
                        text: RuntimeCall::from((&processes, SelectionText(process_id)))
                            .await
                            .unwrap_or_default(),
                    });
                }
                ClientMessage::EnterCopyMode { process_id } => {
                    let _ = RuntimeCall::from((&processes, EnterCopyMode(process_id))).await;
                }
                ClientMessage::ExitCopyMode { process_id } => {
                    let _ = RuntimeCall::from((&processes, ExitCopyMode(process_id))).await;
                }
                ClientMessage::CopyModeKey { process_id, key } => {
                    if let Ok(Some(text)) = RuntimeCall::from((&processes, process_id, key)).await {
                        let _ = outbound.send(ServiceMessage::SelectionText { process_id, text });
                    }
                }
                other => return Err(other),
            }
            Ok(())
        }))
    }
}

pub(super) struct DirectoryListing(pub(super) JoinHandle<()>);

impl
    From<(
        Runtime,
        mpsc::UnboundedSender<ServiceMessage>,
        ProcessId,
        String,
        String,
    )> for DirectoryListing
{
    fn from(
        (processes, outbound, process_id, cwd, path): (
            Runtime,
            mpsc::UnboundedSender<ServiceMessage>,
            ProcessId,
            String,
            String,
        ),
    ) -> Self {
        Self(tokio::spawn(async move {
            let result = match RuntimeCall::<Vec<ProcessInfo>>::from(&processes).await {
                Ok(current)
                    if !current
                        .iter()
                        .any(|process| process.id == process_id && process.cwd == cwd) =>
                {
                    Err("terminal directory has changed".to_string())
                }
                Ok(_) if !Path::new(&path).is_absolute() => {
                    Err("terminal directory is not absolute".into())
                }
                Ok(_) => {
                    ChildDirectoriesFuture::from(Path::new(&path).to_path_buf())
                        .0
                        .await
                }
                Err(error) => Err(error.to_string()),
            };
            let (directories, error) = match result {
                Ok(directories) => (directories, None),
                Err(error) => (Vec::new(), Some(error)),
            };
            let _ = outbound.send(ServiceMessage::ProcessDirectories {
                process_id,
                cwd,
                path,
                directories,
                error,
            });
        }))
    }
}
