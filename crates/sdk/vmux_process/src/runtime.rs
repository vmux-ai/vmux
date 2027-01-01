use std::sync::Arc;

use bevy_ecs::prelude::*;
use tokio::sync::{broadcast, mpsc};
use vmux_api::ProcessId;

#[cfg(any(test, debug_assertions))]
pub use calls::FeedOutput;
pub use calls::{
    EnterCopyMode, ExitCopyMode, ExtendSelection, KillProcess, OutputText, RemoveProcess,
    ResizeProcess, RuntimeCall, SelectWord, SelectionText, TranscriptText,
};
use channels::{
    OpenedProcessQueries, OpenedProcessRequests, ProcessQuerySenders, ProcessRequestSenders,
    QueryInboxes, RequestInboxes,
};
pub use error::ProcessRuntimeError;
pub(crate) use requests::*;

use crate::Update;

mod calls;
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
    queries: Arc<ProcessQuerySenders>,
    wake: mpsc::UnboundedSender<()>,
}

#[derive(Bundle)]
pub struct RuntimeBundle {
    pub handle: RuntimeHandle,
    wake: ProcessWake,
    requests: RequestInboxes,
    queries: QueryInboxes,
}

impl From<mpsc::UnboundedSender<()>> for RuntimeBundle {
    fn from(wake: mpsc::UnboundedSender<()>) -> Self {
        let OpenedProcessRequests(requests, request_inboxes) = OpenedProcessRequests::from(());
        let OpenedProcessQueries(queries, query_inboxes) = OpenedProcessQueries::from(());
        let runtime = Runtime {
            requests: Arc::new(requests),
            queries: Arc::new(queries),
            wake: wake.clone(),
        };
        Self {
            handle: RuntimeHandle(runtime),
            wake: ProcessWake(wake),
            requests: request_inboxes,
            queries: query_inboxes,
        }
    }
}
