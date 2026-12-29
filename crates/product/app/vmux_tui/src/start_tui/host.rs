use std::collections::VecDeque;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{ClientMessage, SharedMessage};
use vmux_ecs::{UiEvent, UiStateWriter};
use vmux_path::{DirectoryEntries, LinkMetadata};
use vmux_transport::{ServiceConnected, ServiceRequest};
use vmux_ui::tui::TuiAnimationActive;

use super::contract::{
    RunStatusKind, StartApproveToolRequest, StartCancelTurnRequest, StartClearTranscriptRequest,
    StartExitRequest, StartFileQueryRequest, StartInitRequest, StartNewSessionRequest, StartPhase,
    StartResumeSessionRequest, StartSelectAgentRequest, StartSelectModeRequest,
    StartSelectModelRequest, StartSubmitPromptRequest, StartTuiUiState, TranscriptEntry,
    TranscriptKind,
};
use super::ingest::StartIngestSet;
use super::protocol::{ListAcpCatalogRequest, SetAcpConfigRequest, SpawnAcpRequest};
use super::state::StartSession;

pub(super) struct StartHostPlugin;

impl Plugin for StartHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_init)
            .add_observer(on_submit_prompt)
            .add_observer(on_select_agent)
            .add_observer(on_select_model)
            .add_observer(on_select_mode)
            .add_observer(on_resume_session)
            .add_observer(on_cancel_turn)
            .add_observer(on_approve_tool)
            .add_observer(on_file_query)
            .add_observer(on_new_session)
            .add_observer(on_clear_transcript)
            .add_observer(on_exit)
            .add_systems(Update, project.after(StartIngestSet));
    }
}

fn on_init(
    trigger: On<UiEvent<StartInitRequest>>,
    mut requests: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    let input = trigger.event();
    let mut session = StartSession::from_init(&input.payload);
    if let Some(req) = ListAcpCatalogRequest::from(&mut session).0 {
        requests.write(req);
    }
    if let Some(resume_id) = input.payload.resume.clone() {
        if let Some(req) = SpawnAcpRequest::from((&mut session, Some(resume_id))).0 {
            requests.write(req);
        }
    } else if !session.pending_prompts.is_empty()
        && !session.resume_latest
        && let Some(req) = SpawnAcpRequest::from((&mut session, None)).0
    {
        requests.write(req);
    }
    commands.entity(input.page).insert(session);
}

fn on_submit_prompt(
    trigger: On<UiEvent<StartSubmitPromptRequest>>,
    connected: Query<(), With<ServiceConnected>>,
    mut sessions: Query<&mut StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    let input = trigger.event();
    let Ok(mut session) = sessions.get_mut(input.page) else {
        return;
    };
    let text = input.payload.text.trim();
    if text.is_empty() {
        return;
    }
    if connected.is_empty() {
        session.error_message = Some("vmux service disconnected".to_string());
        session.dirty = true;
        return;
    }
    if session.prompt_history.last().map(String::as_str) != Some(text) {
        session.prompt_history.push(text.to_string());
    }
    session.messages.push(TranscriptEntry {
        kind: TranscriptKind::User,
        title: String::new(),
        body: text.to_string(),
        is_error: false,
    });
    session.error_message = None;
    session.dirty = true;
    if let Some(sid) = session.active_session_id.clone()
        && session.phase == StartPhase::Active
    {
        session.run_status = RunStatusKind::Streaming;
        let preferred_mode =
            (!session.selected_mode.is_empty()).then(|| session.selected_mode.clone());
        requests.write(ServiceRequest(ClientMessage::Shared(
            SharedMessage::AgentInput {
                sid,
                text: text.to_string(),
                context: None,
                attachments: Vec::new(),
                preferred_mode,
            },
        )));
    } else {
        session.pending_prompts.push(text.to_string());
        let resume_id = session.active_acp_session_id.clone();
        if session.active_session_id.is_none()
            && let Some(req) = SpawnAcpRequest::from((&mut *session, resume_id)).0
        {
            requests.write(req);
        }
    }
}

fn on_select_agent(
    trigger: On<UiEvent<StartSelectAgentRequest>>,
    mut sessions: Query<&mut StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    let input = trigger.event();
    let Ok(mut session) = sessions.get_mut(input.page) else {
        return;
    };
    if !session
        .agents
        .iter()
        .any(|agent| agent.id == input.payload.agent_id)
    {
        return;
    }
    if let Some(sid) = session.active_session_id.take() {
        requests.write(ServiceRequest(ClientMessage::CloseAgentSession { sid }));
    }
    session.selected_agent_id = input.payload.agent_id.clone();
    session.active_acp_session_id = None;
    session.session_title.clear();
    session.pending_prompts.clear();
    session.requested_model = None;
    session.requested_mode = None;
    session.selected_model.clear();
    session.selected_mode.clear();
    session.model_config_id = None;
    session.mode_config_id = None;
    session.resume_latest = false;
    session.phase = StartPhase::Welcome;
    session.run_status = RunStatusKind::Idle;
    session.models.clear();
    session.modes.clear();
    session.recent_sessions.clear();
    session.messages.clear();
    session.streaming_delta.clear();
    session.pending_approval = None;
    session.error_message = None;
    session.dirty = true;
    if let Some(req) = ListAcpCatalogRequest::from(&mut *session).0 {
        requests.write(req);
    }
}

fn on_select_model(
    trigger: On<UiEvent<StartSelectModelRequest>>,
    mut sessions: Query<&mut StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    let input = trigger.event();
    let Ok(mut session) = sessions.get_mut(input.page) else {
        return;
    };
    session.selected_model = input.payload.value.clone();
    session.requested_model = Some(input.payload.value.clone());
    session.dirty = true;
    let config_id = session.model_config_id.clone();
    if let Some(req) =
        SetAcpConfigRequest::from((&mut *session, config_id, input.payload.value.clone())).0
    {
        requests.write(req);
    }
}

fn on_select_mode(
    trigger: On<UiEvent<StartSelectModeRequest>>,
    mut sessions: Query<&mut StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    let input = trigger.event();
    let Ok(mut session) = sessions.get_mut(input.page) else {
        return;
    };
    session.selected_mode = input.payload.value.clone();
    session.requested_mode = Some(input.payload.value.clone());
    session.dirty = true;
    let config_id = session.mode_config_id.clone();
    if let Some(req) =
        SetAcpConfigRequest::from((&mut *session, config_id, input.payload.value.clone())).0
    {
        requests.write(req);
    }
}

fn on_resume_session(
    trigger: On<UiEvent<StartResumeSessionRequest>>,
    mut sessions: Query<&mut StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    let input = trigger.event();
    let Ok(mut session) = sessions.get_mut(input.page) else {
        return;
    };
    if let Some(sid) = session.active_session_id.take() {
        requests.write(ServiceRequest(ClientMessage::CloseAgentSession { sid }));
    }
    session.session_title.clear();
    session.models.clear();
    session.modes.clear();
    session.run_status = RunStatusKind::Idle;
    session.messages.clear();
    session.streaming_delta.clear();
    session.pending_approval = None;
    session.pending_prompts.clear();
    session.error_message = None;
    if let Some(req) =
        SpawnAcpRequest::from((&mut *session, Some(input.payload.acp_session_id.clone()))).0
    {
        requests.write(req);
    }
}

fn on_cancel_turn(
    trigger: On<UiEvent<StartCancelTurnRequest>>,
    mut sessions: Query<&mut StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    let Ok(mut session) = sessions.get_mut(trigger.event().page) else {
        return;
    };
    if let Some(sid) = session.active_session_id.clone() {
        if session.phase == StartPhase::Starting {
            requests.write(ServiceRequest(ClientMessage::CloseAgentSession { sid }));
            session.active_session_id = None;
            session.active_acp_session_id = None;
            session.phase = if session.messages.is_empty() {
                StartPhase::Welcome
            } else {
                StartPhase::Active
            };
        } else {
            requests.write(ServiceRequest(ClientMessage::Shared(
                SharedMessage::AgentCancel { sid },
            )));
        }
        session.run_status = RunStatusKind::Interrupted;
        session.pending_prompts.clear();
        session.dirty = true;
    }
}

fn on_approve_tool(
    trigger: On<UiEvent<StartApproveToolRequest>>,
    mut sessions: Query<&mut StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    let input = trigger.event();
    let Ok(mut session) = sessions.get_mut(input.page) else {
        return;
    };
    let Some(sid) = session.active_session_id.clone() else {
        return;
    };
    requests.write(ServiceRequest(ClientMessage::Shared(
        SharedMessage::AgentApprove {
            sid,
            call_id: input.payload.call_id.clone(),
            decision: input.payload.decision,
        },
    )));
    session.pending_approval = None;
    session.dirty = true;
}

fn on_file_query(
    trigger: On<UiEvent<StartFileQueryRequest>>,
    mut sessions: Query<&mut StartSession>,
) {
    let input = trigger.event();
    let Ok(mut session) = sessions.get_mut(input.page) else {
        return;
    };
    let root = PathBuf::from(&session.workspace);
    let mut results = Vec::new();
    if root.is_dir() {
        let needle = input.payload.query.trim().to_ascii_lowercase();
        let mut queue = VecDeque::new();
        queue.push_back((root.clone(), 0usize));
        let mut visited = 0usize;
        while let Some((dir, depth)) = queue.pop_front() {
            if visited >= 256 || results.len() >= 8 {
                break;
            }
            visited += 1;
            let Ok(DirectoryEntries(read_dir)) = DirectoryEntries::try_from(dir.as_path()) else {
                continue;
            };
            let mut entries: Vec<PathBuf> = read_dir.flatten().map(|entry| entry.path()).collect();
            entries.sort();
            for path in entries {
                let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
                    continue;
                };
                if matches!(
                    name,
                    ".git" | "target" | "node_modules" | ".vmux" | ".next" | "dist" | "build"
                ) {
                    continue;
                }
                let Ok(LinkMetadata(metadata)) = LinkMetadata::try_from(path.as_path()) else {
                    continue;
                };
                if metadata.file_type().is_symlink() {
                    continue;
                }
                let relative = path
                    .strip_prefix(&root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if metadata.is_dir() {
                    if depth < 4 {
                        queue.push_back((path, depth + 1));
                    }
                    continue;
                }
                if needle.is_empty() || relative.to_ascii_lowercase().contains(&needle) {
                    results.push(relative);
                    if results.len() >= 8 {
                        break;
                    }
                }
            }
        }
    }
    session.file_suggestions = results;
    session.dirty = true;
}

fn on_new_session(
    trigger: On<UiEvent<StartNewSessionRequest>>,
    mut sessions: Query<&mut StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
) {
    let Ok(mut session) = sessions.get_mut(trigger.event().page) else {
        return;
    };
    if let Some(sid) = session.active_session_id.take() {
        requests.write(ServiceRequest(ClientMessage::CloseAgentSession { sid }));
    }
    session.active_acp_session_id = None;
    session.session_title.clear();
    session.phase = StartPhase::Welcome;
    session.run_status = RunStatusKind::Idle;
    session.messages.clear();
    session.streaming_delta.clear();
    session.pending_approval = None;
    session.pending_prompts.clear();
    session.error_message = None;
    session.dirty = true;
    if let Some(req) = ListAcpCatalogRequest::from(&mut *session).0 {
        requests.write(req);
    }
}

fn on_clear_transcript(
    trigger: On<UiEvent<StartClearTranscriptRequest>>,
    mut sessions: Query<&mut StartSession>,
) {
    let Ok(mut session) = sessions.get_mut(trigger.event().page) else {
        return;
    };
    session.messages.clear();
    session.streaming_delta.clear();
    session.dirty = true;
}

fn on_exit(
    trigger: On<UiEvent<StartExitRequest>>,
    sessions: Query<&StartSession>,
    mut requests: MessageWriter<ServiceRequest>,
    mut exits: MessageWriter<AppExit>,
) {
    if let Ok(session) = sessions.get(trigger.event().page)
        && let Some(sid) = session.active_session_id.clone()
    {
        requests.write(ServiceRequest(ClientMessage::DetachAgentSession { sid }));
    }
    exits.write(AppExit::Success);
}

fn project(
    mut sessions: Query<(Entity, &mut StartSession)>,
    connected: Query<(), With<ServiceConnected>>,
    mut ui_states: UiStateWriter<StartTuiUiState>,
    mut animations: Query<&mut TuiAnimationActive>,
) {
    let service_connected = !connected.is_empty();
    let mut any_animating = false;
    for (entity, mut session) in &mut sessions {
        if !service_connected
            && session.last_service_connected == Some(true)
            && (session.phase == StartPhase::Starting
                || session.run_status == RunStatusKind::Streaming
                || session.pending_approval.is_some()
                || !session.pending_prompts.is_empty()
                || session.active_session_id.is_some())
        {
            session.active_session_id = None;
            session.pending_prompts.clear();
            session.pending_approval = None;
            session.streaming_delta.clear();
            session.run_status = RunStatusKind::Errored;
            if session.phase == StartPhase::Starting {
                session.phase = StartPhase::Error;
            }
            session.error_message = Some("vmux service disconnected".to_string());
            session.dirty = true;
        }
        if session.phase == StartPhase::Starting || session.run_status == RunStatusKind::Streaming {
            any_animating = true;
        }
        if !session.dirty && session.last_service_connected == Some(service_connected) {
            continue;
        }
        session.dirty = false;
        session.last_service_connected = Some(service_connected);
        let snapshot = StartTuiUiState::project(&session, service_connected);
        ui_states.sync(entity, snapshot);
    }
    if let Ok(mut active) = animations.single_mut()
        && active.0 != any_animating
    {
        active.0 = any_animating;
    }
}

#[cfg(test)]
mod tests {
    use vmux_api::UiEventPermissions;
    use vmux_ecs::ui::UiEmitEvent;
    use vmux_ecs::{
        PageMetadata, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiIpcPlugin,
        UiIpcReady, UiPlugin, UiState,
    };

    use super::super::{PendingApproval, START_PAGE_URL, START_PERMISSIONS};
    use super::*;

    #[test]
    fn cancel_turn_during_starting_closes_session_and_resets_phase() {
        let mut app = App::new();
        app.add_message::<ServiceRequest>()
            .add_observer(on_cancel_turn);
        let mut session = StartSession::from_init(&StartInitRequest {
            workspace: "/tmp".to_string(),
            agent: None,
            model: None,
            mode: None,
            resume: None,
            resume_latest: false,
            initial_prompt: None,
        });
        session.phase = StartPhase::Starting;
        session.active_session_id = Some("sid-1".to_string());
        session.pending_prompts.push("hello".to_string());
        let page = app.world_mut().spawn(session).id();

        app.world_mut().trigger(UiEvent {
            page,
            payload: StartCancelTurnRequest,
        });
        app.update();

        let session = app.world().get::<StartSession>(page).unwrap();
        assert_eq!(session.phase, StartPhase::Welcome);
        assert!(session.active_session_id.is_none());
        assert!(session.pending_prompts.is_empty());
        let closed = app
            .world()
            .resource::<Messages<ServiceRequest>>()
            .get_cursor()
            .read(app.world().resource::<Messages<ServiceRequest>>())
            .any(
                |req| matches!(&req.0, ClientMessage::CloseAgentSession { sid } if sid == "sid-1"),
            );
        assert!(closed);
    }

    #[test]
    fn project_updates_when_service_connection_changes() {
        let mut app = App::new();
        app.add_plugins((UiIpcPlugin, UiPlugin::<StartTuiUiState, ()>::default()))
            .add_observer(|trigger: On<UiEmitEvent>| {
                trigger.event().receipt.mark_delivered();
            })
            .add_systems(Update, project);
        app.world_mut().spawn(UiEventPermissions {
            url: START_PAGE_URL,
            owns_subtree: true,
            permissions: START_PERMISSIONS,
        });
        let mut session = StartSession::from_init(&StartInitRequest {
            workspace: "/tmp".to_string(),
            agent: None,
            model: None,
            mode: None,
            resume: None,
            resume_latest: false,
            initial_prompt: None,
        });
        session.dirty = true;
        let page = app
            .world_mut()
            .spawn((
                session,
                UiState::<StartTuiUiState>::default(),
                UiIpcGeneration(1),
                UiIpcNavigationRevision(1),
                UiIpcEpoch(1),
                UiIpcReady,
                PageMetadata {
                    url: START_PAGE_URL.to_string(),
                    ..Default::default()
                },
            ))
            .id();
        let conn = app.world_mut().spawn(ServiceConnected).id();

        app.update();
        assert!(
            app.world()
                .get::<UiState<StartTuiUiState>>(page)
                .unwrap()
                .retained
                .as_ref()
                .unwrap()
                .service_connected
        );

        app.world_mut().entity_mut(conn).despawn();
        app.update();
        assert!(
            !app.world()
                .get::<UiState<StartTuiUiState>>(page)
                .unwrap()
                .retained
                .as_ref()
                .unwrap()
                .service_connected
        );
    }

    #[test]
    fn service_disconnect_clears_inflight_state_and_stops_animation() {
        let mut app = App::new();
        app.add_plugins((UiIpcPlugin, UiPlugin::<StartTuiUiState, ()>::default()))
            .add_systems(Update, project);
        app.world_mut().spawn((
            Name::new("TuiAnimationActive"),
            TuiAnimationActive::default(),
        ));
        let mut session = StartSession::from_init(&StartInitRequest {
            workspace: "/tmp".to_string(),
            agent: None,
            model: None,
            mode: None,
            resume: None,
            resume_latest: false,
            initial_prompt: None,
        });
        session.phase = StartPhase::Starting;
        session.run_status = RunStatusKind::Streaming;
        session.active_session_id = Some("sid-1".to_string());
        session.pending_prompts.push("queued".to_string());
        session.pending_approval = Some(PendingApproval {
            call_id: "c1".into(),
            tool_name: "bash".into(),
            args_preview: "ls".into(),
        });
        let page = app
            .world_mut()
            .spawn((session, UiState::<StartTuiUiState>::default()))
            .id();
        let conn = app.world_mut().spawn(ServiceConnected).id();

        app.update();
        assert!(
            app.world_mut()
                .query::<&TuiAnimationActive>()
                .single(app.world())
                .unwrap()
                .0
        );

        app.world_mut().entity_mut(conn).despawn();
        app.update();

        let state = app.world().get::<StartSession>(page).unwrap();
        assert_eq!(state.phase, StartPhase::Error);
        assert_eq!(state.run_status, RunStatusKind::Errored);
        assert!(state.active_session_id.is_none());
        assert!(state.pending_prompts.is_empty());
        assert!(state.pending_approval.is_none());
        assert!(state.error_message.is_some());
        assert!(
            !app.world_mut()
                .query::<&TuiAnimationActive>()
                .single(app.world())
                .unwrap()
                .0
        );
    }

    #[test]
    fn resume_session_clears_stale_pending_prompts_status_and_title() {
        let mut app = App::new();
        app.add_message::<ServiceRequest>()
            .add_observer(on_resume_session);
        let mut session = StartSession::from_init(&StartInitRequest {
            workspace: "/tmp".to_string(),
            agent: None,
            model: None,
            mode: None,
            resume: None,
            resume_latest: false,
            initial_prompt: None,
        });
        session.pending_prompts.push("old prompt".to_string());
        session.run_status = RunStatusKind::Streaming;
        session.session_title = "Old Session".to_string();
        let page = app.world_mut().spawn(session).id();

        app.world_mut().trigger(UiEvent {
            page,
            payload: StartResumeSessionRequest {
                acp_session_id: "resumed-1".to_string(),
            },
        });
        app.update();

        let state = app.world().get::<StartSession>(page).unwrap();
        assert!(state.pending_prompts.is_empty());
        assert_eq!(state.run_status, RunStatusKind::Idle);
        assert!(state.session_title.is_empty());
    }
}
