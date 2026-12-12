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

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::KeyboardOwner;
    use vmux_flex::FlexPlugin;
    use vmux_tui_dom::prelude::*;
    use vmux_tui_dom::{CellGrid, CellGridOps, TuiSession, TuiTerminalInput};

    #[test]
    fn question_mark_on_empty_composer_opens_help_picker_without_leaking_text() {
        let mut app = App::new();
        app.add_plugins((FlexPlugin, TuiPlugin::headless(80, 24), StartTuiPlugin))
            .add_systems(Startup, |mut commands: Commands| {
                commands.spawn((TuiPage::new(Page), KeyboardOwner, Name::new("start")));
            });

        app.update();
        app.update();

        app.world_mut()
            .write_message(TuiTerminalInput::Key(TuiKeyEvent {
                code: TuiKeyCode::Char('?'),
                modifiers: TuiKeyModifiers::default(),
                repeat: false,
            }));
        app.update();
        app.update();

        let grid = app
            .world_mut()
            .query_filtered::<&CellGrid, With<TuiSession>>()
            .single(app.world())
            .unwrap();
        let screen = CellGridOps(grid).plain_text();
        assert!(
            screen.contains("Enter") && screen.contains("Esc"),
            "Help picker modal should open on '?' when composer is empty:\n{screen}"
        );
        assert!(
            !screen.contains("❯ ?"),
            "composer must not retain '?' after opening Help picker:\n{screen}"
        );
    }
}
