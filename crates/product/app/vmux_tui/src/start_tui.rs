use bevy_app::prelude::*;
use vmux_ecs::UiPlugin;
use vmux_transport::{ServiceInbound, ServiceRequest};
use vmux_ui::tui::{TuiPageRegistration, TuiPageRegistrationMount};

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
        app.world_mut().spawn((
            TuiPageRegistration {
                url: START_PAGE_URL,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(Page as fn() -> _),
        ));
        app.world_mut().spawn((
            TuiPageRegistration {
                url: SESSIONS_PAGE_URL,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(Page as fn() -> _),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::*;
    use vmux_ecs::KeyboardOwner;
    use vmux_ui::tui::prelude::*;
    use vmux_ui::tui::{CellGrid, TuiSession, TuiTerminalInput};

    #[test]
    fn question_mark_on_empty_composer_opens_help_picker_without_leaking_text() {
        let mut app = App::new();
        app.add_plugins((TuiPlugin::headless(80, 24), StartTuiPlugin))
            .add_systems(Startup, |mut commands: Commands| {
                commands.spawn((
                    (TuiPage::default(), TuiPageMount(Page as fn() -> _)),
                    KeyboardOwner,
                    Name::new("start"),
                ));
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
        let screen = String::from(grid);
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
