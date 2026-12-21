use std::sync::Arc;

use bevy_ecs::prelude::*;
use tokio::sync::{broadcast, mpsc, oneshot};
use vmux_api::protocol::{AgentCommandExit, AgentRunCompletion, CopyModeKey, ProcessInfo};
use vmux_api::{ProcessId, TermSelectionRange};

use channels::{ProcessQuerySenders, ProcessRequestSenders};
pub(crate) use requests::*;

use crate::capture::CaptureOptions;
use crate::{ProcessSnapshot, ProcessUpdate};

mod channels;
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
    queries: Arc<ProcessQuerySenders>,
    wake: mpsc::UnboundedSender<()>,
}

impl ProcessRuntime {
    pub fn new(wake: mpsc::UnboundedSender<()>) -> (Self, impl Bundle) {
        let (requests, request_inboxes) = ProcessRequestSenders::open();
        let (queries, query_inboxes) = ProcessQuerySenders::open();
        (
            Self {
                requests: Arc::new(requests),
                queries: Arc::new(queries),
                wake: wake.clone(),
            },
            (ProcessWake(wake), request_inboxes, query_inboxes),
        )
    }

    pub async fn create(&self, launch: ProcessLaunch) -> Result<ProcessCreated, String> {
        self.request(&self.requests.create, |reply| CreateRequest {
            launch,
            reply,
        })
        .await?
    }

    pub async fn subscribe(
        &self,
        process_id: ProcessId,
    ) -> Result<broadcast::Receiver<ProcessUpdate>, String> {
        self.request(&self.requests.subscribe, |reply| SubscribeRequest {
            process_id,
            reply,
        })
        .await?
    }

    pub async fn subscribe_output(
        &self,
        process_id: ProcessId,
    ) -> Result<broadcast::Receiver<Vec<u8>>, String> {
        self.request(&self.requests.subscribe_output, |reply| {
            SubscribeOutputRequest { process_id, reply }
        })
        .await?
    }

    pub async fn input(&self, process_id: ProcessId, data: Vec<u8>) -> Result<(), String> {
        self.request(&self.requests.input, |reply| InputRequest {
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
    ) -> Result<(), String> {
        self.request(&self.requests.directory, |reply| DirectoryRequest {
            process_id,
            cwd,
            path,
            reply,
        })
        .await?
    }

    pub async fn mouse_wheel(
        &self,
        process_id: ProcessId,
        up: bool,
        col: u16,
        row: u16,
        modifiers: u8,
    ) -> Result<(), String> {
        self.request(&self.requests.mouse_wheel, |reply| MouseWheelRequest {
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
    ) -> Result<(), String> {
        self.request(&self.requests.scroll_window, |reply| ScrollWindowRequest {
            process_id,
            top_row,
            follow,
            reply,
        })
        .await?
    }

    pub async fn resize(&self, process_id: ProcessId, cols: u16, rows: u16) -> Result<(), String> {
        self.request(&self.requests.resize, |reply| ResizeRequest {
            process_id,
            cols,
            rows,
            reply,
        })
        .await?
    }

    pub async fn list(&self) -> Result<Vec<ProcessInfo>, String> {
        self.request(&self.requests.list, |reply| ListRequest { reply })
            .await
    }

    pub async fn remove(&self, process_id: ProcessId) -> Result<(), String> {
        self.request(&self.requests.remove, |reply| RemoveRequest {
            process_id,
            reply,
        })
        .await
    }

    pub async fn kill(&self, process_id: ProcessId) -> Result<(), String> {
        self.request(&self.requests.kill, |reply| KillRequest {
            process_id,
            reply,
        })
        .await?
    }

    pub async fn snapshot(&self, process_id: ProcessId) -> Result<ProcessSnapshot, String> {
        self.request(&self.requests.snapshot, |reply| SnapshotRequest {
            process_id,
            reply,
        })
        .await?
    }

    pub async fn set_selection(
        &self,
        process_id: ProcessId,
        range: Option<TermSelectionRange>,
    ) -> Result<(), String> {
        self.request(&self.requests.set_selection, |reply| SetSelectionRequest {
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
    ) -> Result<(), String> {
        self.request(&self.requests.extend_selection, |reply| {
            ExtendSelectionRequest {
                process_id,
                col,
                row,
                reply,
            }
        })
        .await?
    }

    pub async fn select_word(
        &self,
        process_id: ProcessId,
        col: u16,
        row: u16,
    ) -> Result<(), String> {
        self.request(&self.requests.select_word, |reply| SelectWordRequest {
            process_id,
            col,
            row,
            reply,
        })
        .await?
    }

    pub async fn select_line(&self, process_id: ProcessId, row: u16) -> Result<(), String> {
        self.request(&self.queries.select_line, |reply| SelectLineRequest {
            process_id,
            row,
            reply,
        })
        .await?
    }

    pub async fn selection_text(&self, process_id: ProcessId) -> Result<String, String> {
        self.request(&self.queries.selection_text, |reply| SelectionTextRequest {
            process_id,
            reply,
        })
        .await?
    }

    pub async fn enter_copy_mode(&self, process_id: ProcessId) -> Result<(), String> {
        self.request(&self.queries.enter_copy_mode, |reply| {
            EnterCopyModeRequest { process_id, reply }
        })
        .await?
    }

    pub async fn exit_copy_mode(&self, process_id: ProcessId) -> Result<(), String> {
        self.request(&self.queries.exit_copy_mode, |reply| ExitCopyModeRequest {
            process_id,
            reply,
        })
        .await?
    }

    pub async fn copy_mode_key(
        &self,
        process_id: ProcessId,
        key: CopyModeKey,
    ) -> Result<Option<String>, String> {
        self.request(&self.queries.copy_mode, |reply| CopyModeRequest {
            process_id,
            key,
            reply,
        })
        .await?
    }

    pub async fn shutdown(&self) -> Result<(), String> {
        self.request(&self.queries.shutdown, |reply| ShutdownRequest { reply })
            .await
    }

    pub async fn count(&self) -> Result<u32, String> {
        self.request(&self.queries.count, |reply| CountRequest { reply })
            .await
    }

    pub async fn output(&self, process_id: ProcessId) -> Result<String, String> {
        self.request(&self.queries.output, |reply| OutputRequest {
            process_id,
            reply,
        })
        .await?
    }

    pub async fn capture(
        &self,
        process_id: ProcessId,
        options: CaptureOptions,
    ) -> Result<String, String> {
        self.request(&self.queries.capture, |reply| CaptureRequest {
            process_id,
            options,
            reply,
        })
        .await?
    }

    pub async fn transcript(&self, process_id: ProcessId) -> Result<String, String> {
        self.request(&self.queries.transcript, |reply| TranscriptRequest {
            process_id,
            reply,
        })
        .await?
    }

    pub async fn command_exit(&self, process_id: ProcessId) -> Result<AgentCommandExit, String> {
        self.request(&self.queries.command_exit, |reply| CommandExitRequest {
            process_id,
            reply,
        })
        .await?
    }

    pub async fn run_completion(
        &self,
        process_id: ProcessId,
    ) -> Result<AgentRunCompletion, String> {
        self.request(&self.queries.run_completion, |reply| RunCompletionRequest {
            process_id,
            reply,
        })
        .await?
    }

    pub async fn exit_code(&self, process_id: ProcessId) -> Result<Option<i32>, String> {
        self.request(&self.queries.exit_code, |reply| ExitCodeRequest {
            process_id,
            reply,
        })
        .await?
    }

    #[cfg(any(test, debug_assertions))]
    #[doc(hidden)]
    pub async fn feed_output(&self, process_id: ProcessId, data: Vec<u8>) -> Result<(), String> {
        self.request(&self.queries.feed_output, |reply| FeedOutputRequest {
            process_id,
            data,
            reply,
        })
        .await?
    }

    #[cfg(any(test, debug_assertions))]
    #[doc(hidden)]
    pub async fn is_copy_mode(&self, process_id: ProcessId) -> Result<bool, String> {
        self.request(&self.queries.is_copy_mode, |reply| IsCopyModeRequest {
            process_id,
            reply,
        })
        .await?
    }

    async fn request<T, R>(
        &self,
        sender: &mpsc::UnboundedSender<R>,
        request: impl FnOnce(oneshot::Sender<T>) -> R,
    ) -> Result<T, String> {
        let (reply, receiver) = oneshot::channel();
        sender
            .send(request(reply))
            .map_err(|_| "process runtime unavailable".to_string())?;
        self.wake
            .send(())
            .map_err(|_| "process runtime unavailable".to_string())?;
        receiver
            .await
            .map_err(|_| "process operation was cancelled".to_string())
    }
}
