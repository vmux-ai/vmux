use std::ops::Deref;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use tokio::sync::{broadcast, mpsc, oneshot};
use vmux_api::protocol::{AgentCommandExit, AgentRunCompletion, CopyModeKey, ProcessInfo};
use vmux_api::{ProcessId, TermSelectionRange};

use channels::{ProcessQuerySenders, ProcessRequestSenders};
pub use error::ProcessRuntimeError;
pub(crate) use requests::*;

use crate::capture::CaptureOptions;
use crate::{ProcessSnapshot, ProcessUpdate};

mod channels;
mod error;
mod requests;

pub struct ProcessLaunch {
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

pub struct ProcessCreated {
    pub id: ProcessId,
    pub pid: u32,
    pub updates: broadcast::Receiver<ProcessUpdate>,
}

#[derive(Component, Clone)]
pub struct ProcessRuntimeHandle(pub ProcessRuntime);

#[derive(Clone)]
pub struct ProcessRuntime {
    requests: Arc<ProcessRequestSenders>,
    control: ProcessRuntimeControl,
}

#[derive(Clone)]
pub struct ProcessRuntimeControl {
    requests: Arc<ProcessRequestSenders>,
    selection: ProcessRuntimeSelection,
}

#[derive(Clone)]
pub struct ProcessRuntimeSelection {
    requests: Arc<ProcessRequestSenders>,
    queries: ProcessRuntimeQueries,
}

#[derive(Clone)]
pub struct ProcessRuntimeQueries {
    senders: Arc<ProcessQuerySenders>,
    wake: mpsc::UnboundedSender<()>,
}

struct RequestChannel<'a, R> {
    sender: &'a mpsc::UnboundedSender<R>,
    wake: &'a mpsc::UnboundedSender<()>,
}

impl<R> RequestChannel<'_, R> {
    async fn call<T>(
        self,
        build: impl FnOnce(oneshot::Sender<T>) -> R,
    ) -> Result<T, ProcessRuntimeError> {
        let (reply, receiver) = oneshot::channel();
        self.sender
            .send(build(reply))
            .map_err(|_| ProcessRuntimeError::Unavailable)?;
        self.wake
            .send(())
            .map_err(|_| ProcessRuntimeError::Unavailable)?;
        receiver.await.map_err(|_| ProcessRuntimeError::Cancelled)
    }
}

impl Deref for ProcessRuntime {
    type Target = ProcessRuntimeControl;

    fn deref(&self) -> &Self::Target {
        &self.control
    }
}

impl Deref for ProcessRuntimeControl {
    type Target = ProcessRuntimeSelection;

    fn deref(&self) -> &Self::Target {
        &self.selection
    }
}

impl Deref for ProcessRuntimeSelection {
    type Target = ProcessRuntimeQueries;

    fn deref(&self) -> &Self::Target {
        &self.queries
    }
}

impl ProcessRuntime {
    pub fn new(wake: mpsc::UnboundedSender<()>) -> (Self, impl Bundle) {
        let (requests, request_inboxes) = ProcessRequestSenders::open();
        let (queries, query_inboxes) = ProcessQuerySenders::open();
        let requests = Arc::new(requests);
        let queries = ProcessRuntimeQueries {
            senders: Arc::new(queries),
            wake: wake.clone(),
        };
        let selection = ProcessRuntimeSelection {
            requests: Arc::clone(&requests),
            queries,
        };
        let control = ProcessRuntimeControl {
            requests: Arc::clone(&requests),
            selection,
        };
        (
            Self { requests, control },
            (ProcessWake(wake), request_inboxes, query_inboxes),
        )
    }

    pub async fn create(
        &self,
        launch: ProcessLaunch,
    ) -> Result<ProcessCreated, ProcessRuntimeError> {
        self.channel(&self.requests.create)
            .call(|reply| CreateRequest { launch, reply })
            .await?
    }

    pub async fn subscribe(
        &self,
        process_id: ProcessId,
    ) -> Result<broadcast::Receiver<ProcessUpdate>, ProcessRuntimeError> {
        self.channel(&self.requests.subscribe)
            .call(|reply| SubscribeRequest { process_id, reply })
            .await?
    }

    pub async fn subscribe_output(
        &self,
        process_id: ProcessId,
    ) -> Result<broadcast::Receiver<Vec<u8>>, ProcessRuntimeError> {
        self.channel(&self.requests.subscribe_output)
            .call(|reply| SubscribeOutputRequest { process_id, reply })
            .await?
    }

    pub async fn input(
        &self,
        process_id: ProcessId,
        data: Vec<u8>,
    ) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.requests.input)
            .call(|reply| InputRequest {
                process_id,
                data,
                reply,
            })
            .await?
    }

    pub async fn change_directory(
        &self,
        process_id: ProcessId,
        cwd: String,
        path: String,
    ) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.requests.directory)
            .call(|reply| DirectoryRequest {
                process_id,
                cwd,
                path,
                reply,
            })
            .await?
    }

    fn channel<'a, R>(&'a self, sender: &'a mpsc::UnboundedSender<R>) -> RequestChannel<'a, R> {
        RequestChannel {
            sender,
            wake: &self.control.selection.queries.wake,
        }
    }
}

impl ProcessRuntimeControl {
    pub async fn mouse_wheel(
        &self,
        process_id: ProcessId,
        up: bool,
        col: u16,
        row: u16,
        modifiers: u8,
    ) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.requests.mouse_wheel)
            .call(|reply| MouseWheelRequest {
                process_id,
                up,
                col,
                row,
                modifiers,
                reply,
            })
            .await?
    }

    pub async fn scroll_window(
        &self,
        process_id: ProcessId,
        top_row: u32,
        follow: bool,
    ) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.requests.scroll_window)
            .call(|reply| ScrollWindowRequest {
                process_id,
                top_row,
                follow,
                reply,
            })
            .await?
    }

    pub async fn resize(
        &self,
        process_id: ProcessId,
        cols: u16,
        rows: u16,
    ) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.requests.resize)
            .call(|reply| ResizeRequest {
                process_id,
                cols,
                rows,
                reply,
            })
            .await?
    }

    pub async fn list(&self) -> Result<Vec<ProcessInfo>, ProcessRuntimeError> {
        self.channel(&self.requests.list)
            .call(|reply| ListRequest { reply })
            .await
    }

    pub async fn remove(&self, process_id: ProcessId) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.requests.remove)
            .call(|reply| RemoveRequest { process_id, reply })
            .await
    }

    pub async fn kill(&self, process_id: ProcessId) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.requests.kill)
            .call(|reply| KillRequest { process_id, reply })
            .await?
    }

    pub async fn snapshot(
        &self,
        process_id: ProcessId,
    ) -> Result<ProcessSnapshot, ProcessRuntimeError> {
        self.channel(&self.requests.snapshot)
            .call(|reply| SnapshotRequest { process_id, reply })
            .await?
    }

    fn channel<'a, R>(&'a self, sender: &'a mpsc::UnboundedSender<R>) -> RequestChannel<'a, R> {
        RequestChannel {
            sender,
            wake: &self.selection.queries.wake,
        }
    }
}

impl ProcessRuntimeSelection {
    pub async fn set_selection(
        &self,
        process_id: ProcessId,
        range: Option<TermSelectionRange>,
    ) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.requests.set_selection)
            .call(|reply| SetSelectionRequest {
                process_id,
                range,
                reply,
            })
            .await?
    }

    pub async fn extend_selection(
        &self,
        process_id: ProcessId,
        col: u16,
        row: u16,
    ) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.requests.extend_selection)
            .call(|reply| ExtendSelectionRequest {
                process_id,
                col,
                row,
                reply,
            })
            .await?
    }

    pub async fn select_word(
        &self,
        process_id: ProcessId,
        col: u16,
        row: u16,
    ) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.requests.select_word)
            .call(|reply| SelectWordRequest {
                process_id,
                col,
                row,
                reply,
            })
            .await?
    }

    pub async fn select_line(
        &self,
        process_id: ProcessId,
        row: u16,
    ) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.queries.senders.select_line)
            .call(|reply| SelectLineRequest {
                process_id,
                row,
                reply,
            })
            .await?
    }

    pub async fn selection_text(
        &self,
        process_id: ProcessId,
    ) -> Result<String, ProcessRuntimeError> {
        self.channel(&self.queries.senders.selection_text)
            .call(|reply| SelectionTextRequest { process_id, reply })
            .await?
    }

    pub async fn enter_copy_mode(&self, process_id: ProcessId) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.queries.senders.enter_copy_mode)
            .call(|reply| EnterCopyModeRequest { process_id, reply })
            .await?
    }

    pub async fn exit_copy_mode(&self, process_id: ProcessId) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.queries.senders.exit_copy_mode)
            .call(|reply| ExitCopyModeRequest { process_id, reply })
            .await?
    }

    pub async fn copy_mode_key(
        &self,
        process_id: ProcessId,
        key: CopyModeKey,
    ) -> Result<Option<String>, ProcessRuntimeError> {
        self.channel(&self.queries.senders.copy_mode)
            .call(|reply| CopyModeRequest {
                process_id,
                key,
                reply,
            })
            .await?
    }

    fn channel<'a, R>(&'a self, sender: &'a mpsc::UnboundedSender<R>) -> RequestChannel<'a, R> {
        RequestChannel {
            sender,
            wake: &self.queries.wake,
        }
    }
}

impl ProcessRuntimeQueries {
    pub async fn shutdown(&self) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.senders.shutdown)
            .call(|reply| ShutdownRequest { reply })
            .await
    }

    pub async fn count(&self) -> Result<u32, ProcessRuntimeError> {
        self.channel(&self.senders.count)
            .call(|reply| CountRequest { reply })
            .await
    }

    pub async fn output(&self, process_id: ProcessId) -> Result<String, ProcessRuntimeError> {
        self.channel(&self.senders.output)
            .call(|reply| OutputRequest { process_id, reply })
            .await?
    }

    pub async fn capture(
        &self,
        process_id: ProcessId,
        options: CaptureOptions,
    ) -> Result<String, ProcessRuntimeError> {
        self.channel(&self.senders.capture)
            .call(|reply| CaptureRequest {
                process_id,
                options,
                reply,
            })
            .await?
    }

    pub async fn transcript(&self, process_id: ProcessId) -> Result<String, ProcessRuntimeError> {
        self.channel(&self.senders.transcript)
            .call(|reply| TranscriptRequest { process_id, reply })
            .await?
    }

    pub async fn command_exit(
        &self,
        process_id: ProcessId,
    ) -> Result<AgentCommandExit, ProcessRuntimeError> {
        self.channel(&self.senders.command_exit)
            .call(|reply| CommandExitRequest { process_id, reply })
            .await?
    }

    pub async fn run_completion(
        &self,
        process_id: ProcessId,
    ) -> Result<AgentRunCompletion, ProcessRuntimeError> {
        self.channel(&self.senders.run_completion)
            .call(|reply| RunCompletionRequest { process_id, reply })
            .await?
    }

    pub async fn exit_code(
        &self,
        process_id: ProcessId,
    ) -> Result<Option<i32>, ProcessRuntimeError> {
        self.channel(&self.senders.exit_code)
            .call(|reply| ExitCodeRequest { process_id, reply })
            .await?
    }

    #[cfg(any(test, debug_assertions))]
    #[doc(hidden)]
    pub async fn feed_output(
        &self,
        process_id: ProcessId,
        data: Vec<u8>,
    ) -> Result<(), ProcessRuntimeError> {
        self.channel(&self.senders.feed_output)
            .call(|reply| FeedOutputRequest {
                process_id,
                data,
                reply,
            })
            .await?
    }

    #[cfg(any(test, debug_assertions))]
    #[doc(hidden)]
    pub async fn is_copy_mode(&self, process_id: ProcessId) -> Result<bool, ProcessRuntimeError> {
        self.channel(&self.senders.is_copy_mode)
            .call(|reply| IsCopyModeRequest { process_id, reply })
            .await?
    }

    fn channel<'a, R>(&'a self, sender: &'a mpsc::UnboundedSender<R>) -> RequestChannel<'a, R> {
        RequestChannel {
            sender,
            wake: &self.wake,
        }
    }
}
