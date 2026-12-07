use bevy::prelude::*;
use vmux_ecs::UiPlugin;
use vmux_ecs::service::{ServiceInbound, ServiceRequest};
use vmux_tui_dom::TuiPageRegistration;

pub use contract::{
    AgentOption, ConfigOption, PendingApproval, RecentSessionEntry, RunStatusKind,
    SESSIONS_PAGE_URL, START_PAGE_URL, START_PERMISSIONS, StartApproveToolRequest,
    StartCancelTurnRequest, StartClearTranscriptRequest, StartExitRequest, StartFileQueryRequest,
    StartInitRequest, StartNewSessionRequest, StartPhase, StartResumeSessionRequest,
    StartSelectAgentRequest, StartSelectModeRequest, StartSelectModelRequest,
    StartSubmitPromptRequest, StartTuiUiState, TranscriptEntry, TranscriptKind, WorkspaceSummary,
};
pub use root::Page;

pub mod contract;
mod host;
mod ingest;
mod overlays;
mod protocol;
mod root;
pub(crate) mod state;
mod transcript;

type StartRequests = (
    StartInitRequest,
    StartSubmitPromptRequest,
    StartSelectAgentRequest,
    StartSelectModelRequest,
    StartSelectModeRequest,
    StartResumeSessionRequest,
    StartCancelTurnRequest,
    StartApproveToolRequest,
    StartFileQueryRequest,
    StartNewSessionRequest,
    StartClearTranscriptRequest,
    StartExitRequest,
);

pub struct StartTuiPlugin;

impl Plugin for StartTuiPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ServiceRequest>()
            .add_message::<ServiceInbound>()
            .add_plugins((
                UiPlugin::<StartTuiUiState, StartRequests>::default(),
                ingest::StartIngestPlugin,
                host::StartHostPlugin,
            ));
        app.world_mut()
            .spawn((TuiPageRegistration::subtree(START_PAGE_URL, Page),));
        app.world_mut()
            .spawn((TuiPageRegistration::subtree(SESSIONS_PAGE_URL, Page),));
    }
}
