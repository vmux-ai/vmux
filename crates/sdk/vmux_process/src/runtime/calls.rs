use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::sync::{broadcast, mpsc, oneshot};
use vmux_api::protocol::{AgentCommandExit, AgentRunCompletion, CopyModeKey, ProcessInfo};
use vmux_api::{ProcessId, TermSelectionRange};

use super::requests::*;
use super::{Created, Launch, ProcessRuntimeError, Runtime};
use crate::capture::CaptureOptions;
use crate::{Snapshot, Update};

enum ReplyChannel<T> {
    Direct(oneshot::Receiver<T>),
    Checked(oneshot::Receiver<Result<T, ProcessRuntimeError>>),
    Unavailable,
}

pub struct RuntimeCall<T>(ReplyChannel<T>);

impl<R, F, T> From<(&mpsc::UnboundedSender<R>, &mpsc::UnboundedSender<()>, F)> for RuntimeCall<T>
where
    F: FnOnce(oneshot::Sender<Result<T, ProcessRuntimeError>>) -> R,
{
    fn from(
        (sender, wake, build): (&mpsc::UnboundedSender<R>, &mpsc::UnboundedSender<()>, F),
    ) -> Self {
        let (reply, receiver) = oneshot::channel();
        if sender.send(build(reply)).is_err() || wake.send(()).is_err() {
            return Self(ReplyChannel::Unavailable);
        }
        Self(ReplyChannel::Checked(receiver))
    }
}

struct DirectCall<T>(ReplyChannel<T>);

impl<R, F, T> From<(&mpsc::UnboundedSender<R>, &mpsc::UnboundedSender<()>, F)> for DirectCall<T>
where
    F: FnOnce(oneshot::Sender<T>) -> R,
{
    fn from(
        (sender, wake, build): (&mpsc::UnboundedSender<R>, &mpsc::UnboundedSender<()>, F),
    ) -> Self {
        let (reply, receiver) = oneshot::channel();
        if sender.send(build(reply)).is_err() || wake.send(()).is_err() {
            return Self(ReplyChannel::Unavailable);
        }
        Self(ReplyChannel::Direct(receiver))
    }
}

impl<T> Future for RuntimeCall<T> {
    type Output = Result<T, ProcessRuntimeError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        match &mut self.get_mut().0 {
            ReplyChannel::Unavailable => Poll::Ready(Err(ProcessRuntimeError::Unavailable)),
            ReplyChannel::Direct(receiver) => Pin::new(receiver)
                .poll(cx)
                .map(|result| result.map_err(|_| ProcessRuntimeError::Cancelled)),
            ReplyChannel::Checked(receiver) => Pin::new(receiver).poll(cx).map(|result| {
                result
                    .map_err(|_| ProcessRuntimeError::Cancelled)
                    .and_then(|inner| inner)
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResizeProcess {
    pub process_id: ProcessId,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RemoveProcess(pub ProcessId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KillProcess(pub ProcessId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtendSelection {
    pub process_id: ProcessId,
    pub col: u16,
    pub row: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectWord {
    pub process_id: ProcessId,
    pub col: u16,
    pub row: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionText(pub ProcessId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnterCopyMode(pub ProcessId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitCopyMode(pub ProcessId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputText(pub ProcessId);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TranscriptText(pub ProcessId);

#[cfg(any(test, debug_assertions))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FeedOutput(pub ProcessId);

impl From<(&Runtime, Launch)> for RuntimeCall<Created> {
    fn from((runtime, launch): (&Runtime, Launch)) -> Self {
        Self::from((&runtime.requests.create, &runtime.wake, |reply| {
            CreateRequest { launch, reply }
        }))
    }
}

impl From<(&Runtime, ProcessId)> for RuntimeCall<broadcast::Receiver<Update>> {
    fn from((runtime, process_id): (&Runtime, ProcessId)) -> Self {
        Self::from((&runtime.requests.subscribe, &runtime.wake, |reply| {
            SubscribeRequest { process_id, reply }
        }))
    }
}

impl From<(&Runtime, ProcessId)> for RuntimeCall<broadcast::Receiver<Vec<u8>>> {
    fn from((runtime, process_id): (&Runtime, ProcessId)) -> Self {
        Self::from(
            (&runtime.requests.subscribe_output, &runtime.wake, |reply| {
                SubscribeOutputRequest { process_id, reply }
            }),
        )
    }
}

impl From<(&Runtime, ProcessId, Vec<u8>)> for RuntimeCall<()> {
    fn from((runtime, process_id, data): (&Runtime, ProcessId, Vec<u8>)) -> Self {
        Self::from((&runtime.requests.input, &runtime.wake, |reply| {
            InputRequest {
                process_id,
                data,
                reply,
            }
        }))
    }
}

impl From<(&Runtime, ProcessId, String, String)> for RuntimeCall<()> {
    fn from((runtime, process_id, cwd, path): (&Runtime, ProcessId, String, String)) -> Self {
        Self::from((&runtime.requests.directory, &runtime.wake, |reply| {
            DirectoryRequest {
                process_id,
                cwd,
                path,
                reply,
            }
        }))
    }
}

impl From<(&Runtime, ProcessId, bool, u16, u16, u8)> for RuntimeCall<()> {
    fn from(
        (runtime, process_id, up, col, row, modifiers): (&Runtime, ProcessId, bool, u16, u16, u8),
    ) -> Self {
        Self::from((&runtime.requests.mouse_wheel, &runtime.wake, |reply| {
            MouseWheelRequest {
                process_id,
                up,
                col,
                row,
                modifiers,
                reply,
            }
        }))
    }
}

impl From<(&Runtime, ProcessId, u32, bool)> for RuntimeCall<()> {
    fn from((runtime, process_id, top_row, follow): (&Runtime, ProcessId, u32, bool)) -> Self {
        Self::from((&runtime.requests.scroll_window, &runtime.wake, |reply| {
            ScrollWindowRequest {
                process_id,
                top_row,
                follow,
                reply,
            }
        }))
    }
}

impl From<(&Runtime, ResizeProcess)> for RuntimeCall<()> {
    fn from((runtime, resize): (&Runtime, ResizeProcess)) -> Self {
        Self::from((&runtime.requests.resize, &runtime.wake, |reply| {
            ResizeRequest {
                process_id: resize.process_id,
                cols: resize.cols,
                rows: resize.rows,
                reply,
            }
        }))
    }
}

impl From<&Runtime> for RuntimeCall<Vec<ProcessInfo>> {
    fn from(runtime: &Runtime) -> Self {
        Self(
            DirectCall::from(
                (&runtime.requests.list, &runtime.wake, |reply| ListRequest {
                    reply,
                }),
            )
            .0,
        )
    }
}

impl From<(&Runtime, RemoveProcess)> for RuntimeCall<()> {
    fn from((runtime, RemoveProcess(process_id)): (&Runtime, RemoveProcess)) -> Self {
        Self(
            DirectCall::from((&runtime.requests.remove, &runtime.wake, |reply| {
                RemoveRequest { process_id, reply }
            }))
            .0,
        )
    }
}

impl From<(&Runtime, KillProcess)> for RuntimeCall<()> {
    fn from((runtime, KillProcess(process_id)): (&Runtime, KillProcess)) -> Self {
        Self::from(
            (&runtime.requests.kill, &runtime.wake, |reply| KillRequest {
                process_id,
                reply,
            }),
        )
    }
}

impl From<(&Runtime, ProcessId)> for RuntimeCall<Snapshot> {
    fn from((runtime, process_id): (&Runtime, ProcessId)) -> Self {
        Self::from((&runtime.requests.snapshot, &runtime.wake, |reply| {
            SnapshotRequest { process_id, reply }
        }))
    }
}

impl From<(&Runtime, ProcessId, Option<TermSelectionRange>)> for RuntimeCall<()> {
    fn from(
        (runtime, process_id, range): (&Runtime, ProcessId, Option<TermSelectionRange>),
    ) -> Self {
        Self::from((&runtime.requests.set_selection, &runtime.wake, |reply| {
            SetSelectionRequest {
                process_id,
                range,
                reply,
            }
        }))
    }
}

impl From<(&Runtime, ExtendSelection)> for RuntimeCall<()> {
    fn from((runtime, extend): (&Runtime, ExtendSelection)) -> Self {
        Self::from(
            (&runtime.requests.extend_selection, &runtime.wake, |reply| {
                ExtendSelectionRequest {
                    process_id: extend.process_id,
                    col: extend.col,
                    row: extend.row,
                    reply,
                }
            }),
        )
    }
}

impl From<(&Runtime, SelectWord)> for RuntimeCall<()> {
    fn from((runtime, select): (&Runtime, SelectWord)) -> Self {
        Self::from((&runtime.requests.select_word, &runtime.wake, |reply| {
            SelectWordRequest {
                process_id: select.process_id,
                col: select.col,
                row: select.row,
                reply,
            }
        }))
    }
}

impl From<(&Runtime, ProcessId, u16)> for RuntimeCall<()> {
    fn from((runtime, process_id, row): (&Runtime, ProcessId, u16)) -> Self {
        Self::from((&runtime.queries.select_line, &runtime.wake, |reply| {
            SelectLineRequest {
                process_id,
                row,
                reply,
            }
        }))
    }
}

impl From<(&Runtime, SelectionText)> for RuntimeCall<String> {
    fn from((runtime, SelectionText(process_id)): (&Runtime, SelectionText)) -> Self {
        Self::from((&runtime.queries.selection_text, &runtime.wake, |reply| {
            SelectionTextRequest { process_id, reply }
        }))
    }
}

impl From<(&Runtime, EnterCopyMode)> for RuntimeCall<()> {
    fn from((runtime, EnterCopyMode(process_id)): (&Runtime, EnterCopyMode)) -> Self {
        Self::from((&runtime.queries.enter_copy_mode, &runtime.wake, |reply| {
            EnterCopyModeRequest { process_id, reply }
        }))
    }
}

impl From<(&Runtime, ExitCopyMode)> for RuntimeCall<()> {
    fn from((runtime, ExitCopyMode(process_id)): (&Runtime, ExitCopyMode)) -> Self {
        Self::from((&runtime.queries.exit_copy_mode, &runtime.wake, |reply| {
            ExitCopyModeRequest { process_id, reply }
        }))
    }
}

impl From<(&Runtime, ProcessId, CopyModeKey)> for RuntimeCall<Option<String>> {
    fn from((runtime, process_id, key): (&Runtime, ProcessId, CopyModeKey)) -> Self {
        Self::from((&runtime.queries.copy_mode, &runtime.wake, |reply| {
            CopyModeRequest {
                process_id,
                key,
                reply,
            }
        }))
    }
}

impl From<&Runtime> for RuntimeCall<()> {
    fn from(runtime: &Runtime) -> Self {
        Self(
            DirectCall::from((&runtime.queries.shutdown, &runtime.wake, |reply| {
                ShutdownRequest { reply }
            }))
            .0,
        )
    }
}

impl From<&Runtime> for RuntimeCall<u32> {
    fn from(runtime: &Runtime) -> Self {
        Self(
            DirectCall::from((&runtime.queries.count, &runtime.wake, |reply| {
                CountRequest { reply }
            }))
            .0,
        )
    }
}

impl From<(&Runtime, OutputText)> for RuntimeCall<String> {
    fn from((runtime, OutputText(process_id)): (&Runtime, OutputText)) -> Self {
        Self::from((&runtime.queries.output, &runtime.wake, |reply| {
            OutputRequest { process_id, reply }
        }))
    }
}

impl From<(&Runtime, ProcessId, CaptureOptions)> for RuntimeCall<String> {
    fn from((runtime, process_id, options): (&Runtime, ProcessId, CaptureOptions)) -> Self {
        Self::from((&runtime.queries.capture, &runtime.wake, |reply| {
            CaptureRequest {
                process_id,
                options,
                reply,
            }
        }))
    }
}

impl From<(&Runtime, TranscriptText)> for RuntimeCall<String> {
    fn from((runtime, TranscriptText(process_id)): (&Runtime, TranscriptText)) -> Self {
        Self::from((&runtime.queries.transcript, &runtime.wake, |reply| {
            TranscriptRequest { process_id, reply }
        }))
    }
}

impl From<(&Runtime, ProcessId)> for RuntimeCall<AgentCommandExit> {
    fn from((runtime, process_id): (&Runtime, ProcessId)) -> Self {
        Self::from((&runtime.queries.command_exit, &runtime.wake, |reply| {
            CommandExitRequest { process_id, reply }
        }))
    }
}

impl From<(&Runtime, ProcessId)> for RuntimeCall<AgentRunCompletion> {
    fn from((runtime, process_id): (&Runtime, ProcessId)) -> Self {
        Self::from((&runtime.queries.run_completion, &runtime.wake, |reply| {
            RunCompletionRequest { process_id, reply }
        }))
    }
}

impl From<(&Runtime, ProcessId)> for RuntimeCall<Option<i32>> {
    fn from((runtime, process_id): (&Runtime, ProcessId)) -> Self {
        Self::from((&runtime.queries.exit_code, &runtime.wake, |reply| {
            ExitCodeRequest { process_id, reply }
        }))
    }
}

#[cfg(any(test, debug_assertions))]
impl From<(&Runtime, FeedOutput, Vec<u8>)> for RuntimeCall<()> {
    fn from((runtime, FeedOutput(process_id), data): (&Runtime, FeedOutput, Vec<u8>)) -> Self {
        Self::from((&runtime.queries.feed_output, &runtime.wake, |reply| {
            FeedOutputRequest {
                process_id,
                data,
                reply,
            }
        }))
    }
}

#[cfg(any(test, debug_assertions))]
impl From<(&Runtime, ProcessId)> for RuntimeCall<bool> {
    fn from((runtime, process_id): (&Runtime, ProcessId)) -> Self {
        Self::from((&runtime.queries.is_copy_mode, &runtime.wake, |reply| {
            IsCopyModeRequest { process_id, reply }
        }))
    }
}
