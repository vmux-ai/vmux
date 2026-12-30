use std::future::Future;
use std::ops::Deref;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use bevy_ecs::prelude::*;
use tokio::sync::{broadcast, mpsc, oneshot};
use vmux_api::protocol::{AgentCommandExit, AgentRunCompletion, CopyModeKey, ProcessInfo};
use vmux_api::{ProcessId, TermSelectionRange};

use channels::{
    OpenedProcessQueries, OpenedProcessRequests, ProcessQuerySenders, ProcessRequestSenders,
};
pub use error::ProcessRuntimeError;
pub(crate) use requests::*;

use crate::capture::CaptureOptions;
use crate::{Snapshot, Update};

mod channels;
mod error;
mod requests;

pub struct Launch {
    pub id: ProcessId,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: Vec<(String, String)>,
    pub cols: u16,
    pub rows: u16,
    pub keep_after_exit: bool,
    pub history_limit: Option<usize>,
}

pub struct Created {
    pub id: ProcessId,
    pub pid: u32,
    pub updates: broadcast::Receiver<Update>,
}

#[derive(Component, Clone)]
pub struct RuntimeHandle(pub Runtime);

#[derive(Clone)]
pub struct Runtime {
    requests: Arc<ProcessRequestSenders>,
    control: RuntimeControl,
}

#[derive(Clone)]
pub struct RuntimeControl {
    requests: Arc<ProcessRequestSenders>,
    selection: RuntimeSelection,
}

#[derive(Clone)]
pub struct RuntimeSelection {
    requests: Arc<ProcessRequestSenders>,
    queries: RuntimeQueries,
}

#[derive(Clone)]
pub struct RuntimeQueries {
    senders: Arc<ProcessQuerySenders>,
    wake: mpsc::UnboundedSender<()>,
}

struct RequestChannel<T>(Option<oneshot::Receiver<T>>);

impl<R, F, T> From<(&mpsc::UnboundedSender<R>, &mpsc::UnboundedSender<()>, F)> for RequestChannel<T>
where
    F: FnOnce(oneshot::Sender<T>) -> R,
{
    fn from(
        (sender, wake, build): (&mpsc::UnboundedSender<R>, &mpsc::UnboundedSender<()>, F),
    ) -> Self {
        let (reply, receiver) = oneshot::channel();
        if sender.send(build(reply)).is_err() || wake.send(()).is_err() {
            return Self(None);
        }
        Self(Some(receiver))
    }
}

impl<T> Future for RequestChannel<T> {
    type Output = Result<T, ProcessRuntimeError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let Some(receiver) = self.get_mut().0.as_mut() else {
            return Poll::Ready(Err(ProcessRuntimeError::Unavailable));
        };
        Pin::new(receiver)
            .poll(cx)
            .map(|result| result.map_err(|_| ProcessRuntimeError::Cancelled))
    }
}

impl Deref for Runtime {
    type Target = RuntimeControl;

    fn deref(&self) -> &Self::Target {
        &self.control
    }
}

impl Deref for RuntimeControl {
    type Target = RuntimeSelection;

    fn deref(&self) -> &Self::Target {
        &self.selection
    }
}

impl Deref for RuntimeSelection {
    type Target = RuntimeQueries;

    fn deref(&self) -> &Self::Target {
        &self.queries
    }
}

impl Runtime {
    pub fn new(wake: mpsc::UnboundedSender<()>) -> (Self, impl Bundle) {
        let OpenedProcessRequests(requests, request_inboxes) = OpenedProcessRequests::from(());
        let OpenedProcessQueries(queries, query_inboxes) = OpenedProcessQueries::from(());
        let requests = Arc::new(requests);
        let queries = RuntimeQueries {
            senders: Arc::new(queries),
            wake: wake.clone(),
        };
        let selection = RuntimeSelection {
            requests: Arc::clone(&requests),
            queries,
        };
        let control = RuntimeControl {
            requests: Arc::clone(&requests),
            selection,
        };
        (
            Self { requests, control },
            (ProcessWake(wake), request_inboxes, query_inboxes),
        )
    }

    pub async fn create(&self, launch: Launch) -> Result<Created, ProcessRuntimeError> {
        let wake = &self.control.selection.queries.wake;
        RequestChannel::from((&self.requests.create, wake, |reply| CreateRequest {
            launch,
            reply,
        }))
        .await?
    }

    pub async fn subscribe(
        &self,
        process_id: ProcessId,
    ) -> Result<broadcast::Receiver<Update>, ProcessRuntimeError> {
        let wake = &self.control.selection.queries.wake;
        RequestChannel::from((&self.requests.subscribe, wake, |reply| SubscribeRequest {
            process_id,
            reply,
        }))
        .await?
    }

    pub async fn subscribe_output(
        &self,
        process_id: ProcessId,
    ) -> Result<broadcast::Receiver<Vec<u8>>, ProcessRuntimeError> {
        let wake = &self.control.selection.queries.wake;
        RequestChannel::from((&self.requests.subscribe_output, wake, |reply| {
            SubscribeOutputRequest { process_id, reply }
        }))
        .await?
    }

    pub async fn input(
        &self,
        process_id: ProcessId,
        data: Vec<u8>,
    ) -> Result<(), ProcessRuntimeError> {
        let wake = &self.control.selection.queries.wake;
        RequestChannel::from((&self.requests.input, wake, |reply| InputRequest {
            process_id,
            data,
            reply,
        }))
        .await?
    }

    pub async fn change_directory(
        &self,
        process_id: ProcessId,
        cwd: String,
        path: String,
    ) -> Result<(), ProcessRuntimeError> {
        let wake = &self.control.selection.queries.wake;
        RequestChannel::from((&self.requests.directory, wake, |reply| DirectoryRequest {
            process_id,
            cwd,
            path,
            reply,
        }))
        .await?
    }
}

impl RuntimeControl {
    pub async fn mouse_wheel(
        &self,
        process_id: ProcessId,
        up: bool,
        col: u16,
        row: u16,
        modifiers: u8,
    ) -> Result<(), ProcessRuntimeError> {
        let wake = &self.selection.queries.wake;
        RequestChannel::from((&self.requests.mouse_wheel, wake, |reply| {
            MouseWheelRequest {
                process_id,
                up,
                col,
                row,
                modifiers,
                reply,
            }
        }))
        .await?
    }

    pub async fn scroll_window(
        &self,
        process_id: ProcessId,
        top_row: u32,
        follow: bool,
    ) -> Result<(), ProcessRuntimeError> {
        let wake = &self.selection.queries.wake;
        RequestChannel::from((&self.requests.scroll_window, wake, |reply| {
            ScrollWindowRequest {
                process_id,
                top_row,
                follow,
                reply,
            }
        }))
        .await?
    }

    pub async fn resize(
        &self,
        process_id: ProcessId,
        cols: u16,
        rows: u16,
    ) -> Result<(), ProcessRuntimeError> {
        let wake = &self.selection.queries.wake;
        RequestChannel::from((&self.requests.resize, wake, |reply| ResizeRequest {
            process_id,
            cols,
            rows,
            reply,
        }))
        .await?
    }

    pub async fn list(&self) -> Result<Vec<ProcessInfo>, ProcessRuntimeError> {
        let wake = &self.selection.queries.wake;
        RequestChannel::from((&self.requests.list, wake, |reply| ListRequest { reply })).await
    }

    pub async fn remove(&self, process_id: ProcessId) -> Result<(), ProcessRuntimeError> {
        let wake = &self.selection.queries.wake;
        RequestChannel::from((&self.requests.remove, wake, |reply| RemoveRequest {
            process_id,
            reply,
        }))
        .await
    }

    pub async fn kill(&self, process_id: ProcessId) -> Result<(), ProcessRuntimeError> {
        let wake = &self.selection.queries.wake;
        RequestChannel::from((&self.requests.kill, wake, |reply| KillRequest {
            process_id,
            reply,
        }))
        .await?
    }

    pub async fn snapshot(&self, process_id: ProcessId) -> Result<Snapshot, ProcessRuntimeError> {
        let wake = &self.selection.queries.wake;
        RequestChannel::from((&self.requests.snapshot, wake, |reply| SnapshotRequest {
            process_id,
            reply,
        }))
        .await?
    }
}

impl RuntimeSelection {
    pub async fn set_selection(
        &self,
        process_id: ProcessId,
        range: Option<TermSelectionRange>,
    ) -> Result<(), ProcessRuntimeError> {
        let (tx, wake) = (&self.requests.set_selection, &self.queries.wake);
        RequestChannel::from((tx, wake, |reply| SetSelectionRequest {
            process_id,
            range,
            reply,
        }))
        .await?
    }

    pub async fn extend_selection(
        &self,
        process_id: ProcessId,
        col: u16,
        row: u16,
    ) -> Result<(), ProcessRuntimeError> {
        let (tx, wake) = (&self.requests.extend_selection, &self.queries.wake);
        RequestChannel::from((tx, wake, |reply| ExtendSelectionRequest {
            process_id,
            col,
            row,
            reply,
        }))
        .await?
    }

    pub async fn select_word(
        &self,
        process_id: ProcessId,
        col: u16,
        row: u16,
    ) -> Result<(), ProcessRuntimeError> {
        let (tx, wake) = (&self.requests.select_word, &self.queries.wake);
        RequestChannel::from((tx, wake, |reply| SelectWordRequest {
            process_id,
            col,
            row,
            reply,
        }))
        .await?
    }

    pub async fn select_line(
        &self,
        process_id: ProcessId,
        row: u16,
    ) -> Result<(), ProcessRuntimeError> {
        let (tx, wake) = (&self.queries.senders.select_line, &self.queries.wake);
        RequestChannel::from((tx, wake, |reply| SelectLineRequest {
            process_id,
            row,
            reply,
        }))
        .await?
    }

    pub async fn selection_text(
        &self,
        process_id: ProcessId,
    ) -> Result<String, ProcessRuntimeError> {
        let (tx, wake) = (&self.queries.senders.selection_text, &self.queries.wake);
        RequestChannel::from((tx, wake, |reply| SelectionTextRequest { process_id, reply })).await?
    }

    pub async fn enter_copy_mode(&self, process_id: ProcessId) -> Result<(), ProcessRuntimeError> {
        let (tx, wake) = (&self.queries.senders.enter_copy_mode, &self.queries.wake);
        RequestChannel::from((tx, wake, |reply| EnterCopyModeRequest { process_id, reply })).await?
    }

    pub async fn exit_copy_mode(&self, process_id: ProcessId) -> Result<(), ProcessRuntimeError> {
        let (tx, wake) = (&self.queries.senders.exit_copy_mode, &self.queries.wake);
        RequestChannel::from((tx, wake, |reply| ExitCopyModeRequest { process_id, reply })).await?
    }

    pub async fn copy_mode_key(
        &self,
        process_id: ProcessId,
        key: CopyModeKey,
    ) -> Result<Option<String>, ProcessRuntimeError> {
        let (tx, wake) = (&self.queries.senders.copy_mode, &self.queries.wake);
        RequestChannel::from((tx, wake, |reply| CopyModeRequest {
            process_id,
            key,
            reply,
        }))
        .await?
    }
}

impl RuntimeQueries {
    pub async fn shutdown(&self) -> Result<(), ProcessRuntimeError> {
        RequestChannel::from((&self.senders.shutdown, &self.wake, |reply| {
            ShutdownRequest { reply }
        }))
        .await
    }

    pub async fn count(&self) -> Result<u32, ProcessRuntimeError> {
        RequestChannel::from((&self.senders.count, &self.wake, |reply| CountRequest {
            reply,
        }))
        .await
    }

    pub async fn output(&self, process_id: ProcessId) -> Result<String, ProcessRuntimeError> {
        RequestChannel::from((&self.senders.output, &self.wake, |reply| OutputRequest {
            process_id,
            reply,
        }))
        .await?
    }

    pub async fn capture(
        &self,
        process_id: ProcessId,
        options: CaptureOptions,
    ) -> Result<String, ProcessRuntimeError> {
        RequestChannel::from((&self.senders.capture, &self.wake, |reply| CaptureRequest {
            process_id,
            options,
            reply,
        }))
        .await?
    }

    pub async fn transcript(&self, process_id: ProcessId) -> Result<String, ProcessRuntimeError> {
        RequestChannel::from((&self.senders.transcript, &self.wake, |reply| {
            TranscriptRequest { process_id, reply }
        }))
        .await?
    }

    pub async fn command_exit(
        &self,
        process_id: ProcessId,
    ) -> Result<AgentCommandExit, ProcessRuntimeError> {
        RequestChannel::from((&self.senders.command_exit, &self.wake, |reply| {
            CommandExitRequest { process_id, reply }
        }))
        .await?
    }

    pub async fn run_completion(
        &self,
        process_id: ProcessId,
    ) -> Result<AgentRunCompletion, ProcessRuntimeError> {
        RequestChannel::from((&self.senders.run_completion, &self.wake, |reply| {
            RunCompletionRequest { process_id, reply }
        }))
        .await?
    }

    pub async fn exit_code(
        &self,
        process_id: ProcessId,
    ) -> Result<Option<i32>, ProcessRuntimeError> {
        RequestChannel::from((&self.senders.exit_code, &self.wake, |reply| {
            ExitCodeRequest { process_id, reply }
        }))
        .await?
    }

    #[cfg(any(test, debug_assertions))]
    #[doc(hidden)]
    pub async fn feed_output(
        &self,
        process_id: ProcessId,
        data: Vec<u8>,
    ) -> Result<(), ProcessRuntimeError> {
        RequestChannel::from((&self.senders.feed_output, &self.wake, |reply| {
            FeedOutputRequest {
                process_id,
                data,
                reply,
            }
        }))
        .await?
    }

    #[cfg(any(test, debug_assertions))]
    #[doc(hidden)]
    pub async fn is_copy_mode(&self, process_id: ProcessId) -> Result<bool, ProcessRuntimeError> {
        RequestChannel::from((&self.senders.is_copy_mode, &self.wake, |reply| {
            IsCopyModeRequest { process_id, reply }
        }))
        .await?
    }
}
