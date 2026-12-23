use bevy_ecs::prelude::*;
use tokio::sync::{broadcast, mpsc, oneshot};
use vmux_api::protocol::{AgentCommandExit, AgentRunCompletion, CopyModeKey, ProcessInfo};
use vmux_api::{ProcessId, TermSelectionRange};

use super::{ProcessCreated, ProcessLaunch, ProcessRuntimeError};
use crate::capture::CaptureOptions;
use crate::{ProcessSnapshot, ProcessUpdate};

#[derive(Component)]
pub(crate) struct ProcessWake(pub(crate) mpsc::UnboundedSender<()>);

#[derive(Component)]
pub(crate) struct RuntimeInbox<T: Send + Sync + 'static>(pub(crate) mpsc::UnboundedReceiver<T>);

pub(crate) struct CreateRequest {
    pub(crate) launch: ProcessLaunch,
    pub(crate) reply: oneshot::Sender<Result<ProcessCreated, ProcessRuntimeError>>,
}

pub(crate) struct SubscribeRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply:
        oneshot::Sender<Result<broadcast::Receiver<ProcessUpdate>, ProcessRuntimeError>>,
}

pub(crate) struct SubscribeOutputRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<broadcast::Receiver<Vec<u8>>, ProcessRuntimeError>>,
}

pub(crate) struct InputRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) data: Vec<u8>,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct MouseWheelRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) up: bool,
    pub(crate) col: u16,
    pub(crate) row: u16,
    pub(crate) modifiers: u8,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct ScrollWindowRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) top_row: u32,
    pub(crate) follow: bool,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct ResizeRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct ListRequest {
    pub(crate) reply: oneshot::Sender<Vec<ProcessInfo>>,
}

pub(crate) struct RemoveRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<()>,
}

pub(crate) struct KillRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct SnapshotRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<ProcessSnapshot, ProcessRuntimeError>>,
}

pub(crate) struct SetSelectionRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) range: Option<TermSelectionRange>,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct ExtendSelectionRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) col: u16,
    pub(crate) row: u16,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct SelectWordRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) col: u16,
    pub(crate) row: u16,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct SelectLineRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) row: u16,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct SelectionTextRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<String, ProcessRuntimeError>>,
}

pub(crate) struct EnterCopyModeRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct ExitCopyModeRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

pub(crate) struct CopyModeRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) key: CopyModeKey,
    pub(crate) reply: oneshot::Sender<Result<Option<String>, ProcessRuntimeError>>,
}

pub(crate) struct ShutdownRequest {
    pub(crate) reply: oneshot::Sender<()>,
}

pub(crate) struct CountRequest {
    pub(crate) reply: oneshot::Sender<u32>,
}

pub(crate) struct OutputRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<String, ProcessRuntimeError>>,
}

pub(crate) struct CaptureRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) options: CaptureOptions,
    pub(crate) reply: oneshot::Sender<Result<String, ProcessRuntimeError>>,
}

pub(crate) struct TranscriptRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<String, ProcessRuntimeError>>,
}

pub(crate) struct CommandExitRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<AgentCommandExit, ProcessRuntimeError>>,
}

pub(crate) struct RunCompletionRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<AgentRunCompletion, ProcessRuntimeError>>,
}

pub(crate) struct ExitCodeRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<Option<i32>, ProcessRuntimeError>>,
}

pub(crate) struct DirectoryRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) cwd: String,
    pub(crate) path: String,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

#[cfg(any(test, debug_assertions))]
pub(crate) struct FeedOutputRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) data: Vec<u8>,
    pub(crate) reply: oneshot::Sender<Result<(), ProcessRuntimeError>>,
}

#[cfg(any(test, debug_assertions))]
pub(crate) struct IsCopyModeRequest {
    pub(crate) process_id: ProcessId,
    pub(crate) reply: oneshot::Sender<Result<bool, ProcessRuntimeError>>,
}
