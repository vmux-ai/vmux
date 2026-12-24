use agent_client_protocol::schema::v1::{ContentBlock, SessionUpdate};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use tokio::sync::oneshot;
use vmux_api::protocol::{
    AgentFileTouched, AgentPayload, AgentRequest, AgentRequestId, ServiceMessage, SharedEvent,
};
use vmux_api::session::{AssistantBlock, Message};
use vmux_ecs::Order;
use vmux_ecs::channel::ChannelReceived;

use super::file_touch::FileTouchTracker;
use super::{
    AcpMessage, AcpTranscriptEntry, AcpTranscripts, ApplySessionUpdate, BeginHistoryReplay,
    EmitFileTouched, EmitProposedDiff, EmitTranscriptSnapshot, FinishHistoryReplay,
    RecordUserMessage, ResolveApprovalDetails, TranscriptWriter,
};
use crate::acp::workspace::WorkspaceLocation;
use crate::acp::{
    AcpHistoryReplay, AcpProjectionEvent, AcpSessionConfigs, AcpSessionCwd, AcpSessionShared,
    SessionId,
};

pub(super) struct ObserverPlugin;

impl Plugin for ObserverPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(dispatch_transcript)
            .add_observer(begin_history_replay)
            .add_observer(apply_config_update)
            .add_observer(apply_session_update)
            .add_observer(finish_history_replay)
            .add_observer(emit_transcript_snapshot)
            .add_observer(emit_proposed_diff)
            .add_observer(emit_file_touched)
            .add_observer(resolve_approval_details)
            .add_observer(record_user_message);
    }
}

fn dispatch_transcript(
    mut trigger: On<ChannelReceived<AcpProjectionEvent>>,
    mut commands: Commands,
) {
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
    mut transcript: TranscriptWriter,
    mut touches: FileTouchTracker,
) {
    let session = trigger.event().session;
    transcript.clear(session);
    touches.clear(session);
    if let Ok(mut replay) = sessions.get_mut(session) {
        replay.active = true;
    }
}

fn finish_history_replay(
    trigger: On<FinishHistoryReplay>,
    mut sessions: Query<&mut AcpHistoryReplay>,
    mut transcript: TranscriptWriter,
    mut touches: FileTouchTracker,
    mut commands: Commands,
) {
    let session = trigger.event().session;
    let loaded = trigger.event().loaded;
    if !loaded {
        transcript.clear(session);
        touches.clear(session);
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
            let mut next = AcpSessionConfigs::from_acp(&config.config_options, None);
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
        shared.0.emit(ServiceMessage::AcpSessionConfigState {
            sid: sid.0.clone(),
            configs: configs.0.clone(),
        });
    }
}

fn apply_session_update(
    trigger: On<ApplySessionUpdate>,
    mut sessions: Query<(
        &SessionId,
        &AcpSessionShared,
        &AcpHistoryReplay,
        Option<&mut AcpSessionCwd>,
    )>,
    mut transcript: TranscriptWriter,
    mut touches: FileTouchTracker,
    mut commands: Commands,
) {
    let session = trigger.event().session;
    let Ok((sid, shared, replay, mut session_cwd)) = sessions.get_mut(session) else {
        return;
    };
    let update = trigger.event().update.as_ref();
    let replay_active = replay.active;
    match update {
        SessionUpdate::AgentMessageChunk(chunk) => {
            if let ContentBlock::Text(text) = &chunk.content {
                transcript.append_assistant_chunk(session, &text.text, false);
                if !replay_active {
                    shared
                        .0
                        .emit(ServiceMessage::Shared(SharedEvent::AgentDelta {
                            sid: sid.0.clone(),
                            text: text.text.clone(),
                        }));
                    commands.trigger(EmitTranscriptSnapshot { session });
                }
            }
        }
        SessionUpdate::UserMessageChunk(chunk) => {
            if let ContentBlock::Text(text) = &chunk.content {
                transcript.append_user_chunk(session, &text.text);
                if !replay_active {
                    commands.trigger(EmitTranscriptSnapshot { session });
                }
            }
        }
        SessionUpdate::AgentThoughtChunk(chunk) => {
            if let ContentBlock::Text(text) = &chunk.content {
                transcript.append_assistant_chunk(session, &text.text, true);
                if !replay_active {
                    commands.trigger(EmitTranscriptSnapshot { session });
                }
            }
        }
        SessionUpdate::Plan(plan) => {
            transcript.upsert_plan(session, plan.clone());
            shared.0.publish_session_plan(plan);
            if !replay_active {
                commands.trigger(EmitTranscriptSnapshot { session });
            }
        }
        SessionUpdate::ToolCall(tc) => {
            transcript.apply_tool_call(session, tc, replay_active, &mut touches);
        }
        SessionUpdate::ToolCallUpdate(update) => {
            transcript.apply_tool_call_update(session, update, replay_active, &mut touches);
        }
        SessionUpdate::SessionInfoUpdate(info) => {
            if let Some(title) = info.title.value() {
                shared.0.publish_session_title(title);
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
                && let Ok(workspace) =
                    WorkspaceLocation::new(name.to_string(), branch.to_string(), cwd, workspace_cwd)
            {
                let current_cwd = session_cwd
                    .as_deref()
                    .map(|cwd| cwd.0.clone())
                    .unwrap_or_else(|| shared.0.cwd());
                if workspace.allowed_from(&current_cwd) {
                    if let Some(session_cwd) = session_cwd.as_deref_mut() {
                        session_cwd.0 = workspace.working_directory.clone();
                    }
                    shared.0.publish_workspace_change(&workspace);
                }
            }
        }
        _ => {}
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
    let messages = AcpTranscripts(&transcripts).messages(session);
    shared.0.emit(shared.0.snapshot_message(&messages));
}

fn emit_proposed_diff(
    trigger: On<EmitProposedDiff>,
    sessions: Query<(&SessionId, &AcpSessionShared)>,
) {
    let event = trigger.event();
    let Ok((sid, shared)) = sessions.get(event.session) else {
        return;
    };
    shared.0.emit(ServiceMessage::AcpProposedDiff {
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
    shared.0.emit(ServiceMessage::AgentRequest {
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
    let resolved = query.resolve(projected);
    let response = std::mem::replace(
        &mut trigger.event_mut().request.response,
        oneshot::channel().0,
    );
    let _ = response.send(resolved);
}

fn record_user_message(
    trigger: On<RecordUserMessage>,
    mut transcript: TranscriptWriter,
    mut commands: Commands,
) {
    let event = trigger.event();
    transcript.spawn_entry(
        event.session,
        Message::user_with_attachments(event.text.clone(), event.attachments.clone()),
    );
    commands.trigger(EmitTranscriptSnapshot {
        session: event.session,
    });
}
