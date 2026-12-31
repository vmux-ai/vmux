use std::mem;
use std::path::PathBuf;

use agent_client_protocol::schema::v1::SessionUpdate;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use tokio::sync::oneshot;
use vmux_api::protocol::{
    AgentFileTouched, AgentPayload, AgentPromptEnvelope, AgentRequest, AgentRequestId,
    ServiceMessage, SharedEvent,
};
use vmux_api::session::{AssistantBlock, Message};
use vmux_ecs::Order;
use vmux_ecs::channel::ChannelReceived;

use super::blocks::BlocksPlugin;
use super::file_touch::FileTouchPlugin;
use super::tool_call::ToolCallPlugin;
use super::{
    AcpMessage, AcpProjectionOrder, AcpTranscriptEntry, AcpTranscripts, ApplySessionUpdate,
    BeginHistoryReplay, EmitFileTouched, EmitProposedDiff, EmitTranscriptSnapshot,
    FinishHistoryReplay, RecordUserMessage, ResolveApprovalDetails,
};
use crate::acp::workspace::{WorkspaceAllowed, WorkspaceLocation};
use crate::acp::{
    AcpHistoryReplay, AcpProjectionEvent, AcpSessionConfigs, AcpSessionCwd, AcpSessionShared,
    SessionId,
};

pub(super) struct ObserverPlugin;

impl Plugin for ObserverPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(route_transcript)
            .add_observer(begin_history_replay)
            .add_observer(apply_config_update)
            .add_plugins((BlocksPlugin, ToolCallPlugin, FileTouchPlugin))
            .add_observer(apply_session_info)
            .add_observer(finish_history_replay)
            .add_observer(emit_transcript_snapshot)
            .add_observer(emit_proposed_diff)
            .add_observer(emit_file_touched)
            .add_observer(resolve_approval_details)
            .add_observer(record_user_message);
    }
}

fn route_transcript(mut trigger: On<ChannelReceived<AcpProjectionEvent>>, mut commands: Commands) {
    let handled = matches!(
        trigger.event().item.as_ref(),
        Some(
            AcpProjectionEvent::BeginHistoryReplay
                | AcpProjectionEvent::SessionUpdate(_)
                | AcpProjectionEvent::FinishHistoryReplay { .. }
                | AcpProjectionEvent::RequestSnapshot
                | AcpProjectionEvent::ApprovalDetails(_)
        )
    );
    if !handled {
        return;
    }
    let session = trigger.event().entity;
    let Some(event) = trigger.event_mut().item.take() else {
        return;
    };
    match event {
        AcpProjectionEvent::BeginHistoryReplay => {
            commands.trigger(BeginHistoryReplay { session });
        }
        AcpProjectionEvent::SessionUpdate(update) => {
            commands.trigger(ApplySessionUpdate { session, update });
        }
        AcpProjectionEvent::FinishHistoryReplay { loaded } => {
            commands.trigger(FinishHistoryReplay { session, loaded });
        }
        AcpProjectionEvent::RequestSnapshot => {
            commands.trigger(EmitTranscriptSnapshot { session });
        }
        AcpProjectionEvent::ApprovalDetails(request) => {
            commands.trigger(ResolveApprovalDetails { session, request });
        }
        _ => {}
    }
}

fn begin_history_replay(
    trigger: On<BeginHistoryReplay>,
    mut sessions: Query<&mut AcpHistoryReplay>,
    entries: Query<(Entity, &ChildOf), With<AcpTranscriptEntry>>,
    mut commands: Commands,
) {
    let session = trigger.event().session;
    for (entity, parent) in &entries {
        if parent.parent() == session {
            commands.entity(entity).despawn();
        }
    }
    if let Ok(mut replay) = sessions.get_mut(session) {
        replay.active = true;
    }
}

fn finish_history_replay(
    trigger: On<FinishHistoryReplay>,
    mut sessions: Query<&mut AcpHistoryReplay>,
    entries: Query<(Entity, &ChildOf), With<AcpTranscriptEntry>>,
    mut commands: Commands,
) {
    let session = trigger.event().session;
    let loaded = trigger.event().loaded;
    if !loaded {
        for (entity, parent) in &entries {
            if parent.parent() == session {
                commands.entity(entity).despawn();
            }
        }
    }
    if let Ok(mut replay) = sessions.get_mut(session) {
        replay.active = false;
    }
    commands.trigger(EmitTranscriptSnapshot { session });
}

fn apply_config_update(
    trigger: On<ApplySessionUpdate>,
    mut sessions: Query<(&SessionId, &AcpSessionShared, &mut AcpSessionConfigs)>,
) {
    let session = trigger.event().session;
    let Ok((sid, shared, mut configs)) = sessions.get_mut(session) else {
        return;
    };
    let changed = match trigger.event().update.as_ref() {
        SessionUpdate::ConfigOptionUpdate(config) => {
            let legacy = configs
                .0
                .iter()
                .find(|config| config.config_id.is_none())
                .cloned();
            let mut next = AcpSessionConfigs::from((config.config_options.as_slice(), None));
            if !next
                .0
                .iter()
                .any(|config| config.category.as_deref() == Some("mode"))
                && let Some(legacy) = legacy
            {
                next.0.push(legacy);
            }
            if *configs == next {
                false
            } else {
                *configs = next;
                true
            }
        }
        SessionUpdate::CurrentModeUpdate(current) => {
            let value = current.current_mode_id.to_string();
            let Some(config) = configs
                .0
                .iter_mut()
                .find(|config| config.config_id.is_none())
            else {
                return;
            };
            if config.current_value == value
                || !config.values.iter().any(|option| option.value == value)
            {
                false
            } else {
                config.current_value = value;
                true
            }
        }
        _ => false,
    };
    if changed {
        let _ = shared
            .0
            .stream_tx
            .send(ServiceMessage::AcpSessionConfigState {
                sid: sid.0.clone(),
                configs: configs.0.clone(),
            });
    }
}

fn apply_session_info(
    trigger: On<ApplySessionUpdate>,
    mut sessions: Query<(&AcpSessionShared, Option<&mut AcpSessionCwd>)>,
) {
    let session = trigger.event().session;
    let Ok((shared, mut session_cwd)) = sessions.get_mut(session) else {
        return;
    };
    if let SessionUpdate::SessionInfoUpdate(info) = trigger.event().update.as_ref() {
        if let Some(title) = info.title.value() {
            let unwrapped = AgentPromptEnvelope::new(title)
                .display()
                .unwrap_or(title)
                .trim();
            if !unwrapped.is_empty() && !unwrapped.contains("<vmux_handoff_context>") {
                let _ = shared
                    .0
                    .stream_tx
                    .send(ServiceMessage::AcpSessionTitleUpdated {
                        sid: shared.0.sid.clone(),
                        title: unwrapped.to_string(),
                    });
            }
        }
        if let Some(worktree) = info.meta.as_ref().and_then(|meta| meta.get("worktree"))
            && let (Some(name), Some(branch), Some(cwd), Some(workspace_cwd)) = (
                worktree.get("name").and_then(|value| value.as_str()),
                worktree.get("branch").and_then(|value| value.as_str()),
                worktree.get("cwd").and_then(|value| value.as_str()),
                worktree
                    .get("workspaceCwd")
                    .and_then(|value| value.as_str()),
            )
            && let Ok(workspace) = WorkspaceLocation::try_from((
                name.to_string(),
                branch.to_string(),
                PathBuf::from(cwd),
                PathBuf::from(workspace_cwd),
            ))
        {
            let current_cwd = session_cwd
                .as_deref()
                .map(|cwd| cwd.0.clone())
                .unwrap_or_else(|| PathBuf::from(shared.0.as_ref()));
            if bool::from(WorkspaceAllowed(&workspace, &current_cwd)) {
                if let Some(session_cwd) = session_cwd.as_deref_mut() {
                    session_cwd.0 = workspace.working_directory.clone();
                }
                *shared
                    .0
                    .env
                    .cwd
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    workspace.working_directory.clone();
                let _ = shared.0.stream_tx.send(ServiceMessage::Shared(
                    SharedEvent::AcpWorkspaceChanged {
                        sid: shared.0.sid.clone(),
                        name: workspace.name.clone(),
                        branch: workspace.revision.clone(),
                        cwd: workspace.working_directory.to_string_lossy().into_owned(),
                        workspace_cwd: workspace.project_directory.to_string_lossy().into_owned(),
                    },
                ));
            }
        }
    }
    shared
        .0
        .projector_updates
        .send_modify(|revision| *revision += 1);
}

fn emit_transcript_snapshot(
    trigger: On<EmitTranscriptSnapshot>,
    sessions: Query<&AcpSessionShared>,
    transcripts: Query<(&ChildOf, &Order, &AcpMessage), With<AcpTranscriptEntry>>,
) {
    let session = trigger.event().session;
    let Ok(shared) = sessions.get(session) else {
        return;
    };
    let messages = Vec::from(AcpTranscripts(&transcripts, session));
    let _ = shared
        .0
        .stream_tx
        .send(ServiceMessage::Shared(SharedEvent::AgentMessagesSnapshot {
            sid: shared.0.sid.clone(),
            messages,
        }));
}

fn emit_proposed_diff(
    trigger: On<EmitProposedDiff>,
    sessions: Query<(&SessionId, &AcpSessionShared)>,
) {
    let event = trigger.event();
    let Ok((sid, shared)) = sessions.get(event.session) else {
        return;
    };
    let _ = shared.0.stream_tx.send(ServiceMessage::AcpProposedDiff {
        sid: sid.0.clone(),
        call_id: event.call_id.clone(),
        path: event.path.clone(),
        old_text: event.old_text.clone(),
        new_text: event.new_text.clone(),
    });
}

fn emit_file_touched(trigger: On<EmitFileTouched>, sessions: Query<&AcpSessionShared>) {
    let event = trigger.event();
    let Ok(shared) = sessions.get(event.session) else {
        return;
    };
    let Ok(request) = AgentRequest::try_from(AgentPayload(&AgentFileTouched {
        anchor: shared.0.anchor,
        path: event.path.clone(),
        line: event.line,
        col: None,
        end_col: None,
        kind: event.kind,
    })) else {
        return;
    };
    let _ = shared.0.stream_tx.send(ServiceMessage::AgentRequest {
        request_id: AgentRequestId::new(),
        anchor: Some(shared.0.anchor),
        request,
    });
}

fn resolve_approval_details(
    mut trigger: On<ResolveApprovalDetails>,
    entries: Query<(&ChildOf, &AcpMessage), With<AcpTranscriptEntry>>,
) {
    let session = trigger.event().session;
    let query = &trigger.event().request.query;
    let mut projected = None;
    'entries: for (parent, message) in &entries {
        if parent.parent() != session {
            continue;
        }
        let Message::Assistant { blocks } = &message.0 else {
            continue;
        };
        for block in blocks {
            match block {
                AssistantBlock::ToolUse {
                    call_id,
                    name,
                    args,
                    ..
                } if call_id == &query.call_id => {
                    projected = Some((name.clone(), args.clone()));
                    break 'entries;
                }
                AssistantBlock::Subagent(subagent) if subagent.call_id == query.call_id => {
                    projected = Some((subagent.title.clone(), subagent.raw_input.clone()));
                    break 'entries;
                }
                _ => {}
            }
        }
    }
    let resolved = match (query.name.clone(), query.args.clone(), projected) {
        (Some(name), Some(args), _) => Some((name, args)),
        (Some(name), None, Some((_, args))) => Some((name, args)),
        (Some(name), None, None) => Some((name, "{}".to_string())),
        (None, Some(args), Some((name, _))) => Some((name, args)),
        (None, None, Some((name, args))) => Some((name, args)),
        (None, _, None) => None,
    };
    let response = mem::replace(
        &mut trigger.event_mut().request.response,
        oneshot::channel().0,
    );
    let _ = response.send(resolved);
}

fn record_user_message(
    trigger: On<RecordUserMessage>,
    mut orders: Query<&mut AcpProjectionOrder>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let order = match orders.get_mut(event.session) {
        Ok(mut counter) => {
            let current = counter.0;
            counter.0 = counter.0.saturating_add(1);
            Order(current)
        }
        Err(_) => Order(0),
    };
    commands.spawn((
        AcpTranscriptEntry,
        AcpMessage(Message::user_with_attachments(
            event.text.clone(),
            event.attachments.clone(),
        )),
        order,
        ChildOf(event.session),
    ));
    commands.trigger(EmitTranscriptSnapshot {
        session: event.session,
    });
}
