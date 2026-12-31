use std::cmp::Reverse;
use std::mem;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Entity, IntoScheduleConfigs, Query, Single, SystemSet, With,
};
use vmux_api::protocol::{ServiceMessage, SharedEvent};
use vmux_api::session::{Message, RemoteSession, RemoteStatus};
use vmux_contract::session::SessionId;
use vmux_ecs::channel::SpawnReceiver;
use vmux_ecs::{AsyncTaskHandle, CreatedAt, Order};
use vmux_ecs::{Shutdown, ShutdownComplete, ShutdownPending};

use super::projection::{AcpMessage, AcpTranscriptEntry, AcpTranscripts};
use super::{
    AcpAgentName, AcpApprovalState, AcpCloseInput, AcpHistoryReplay, AcpRunState, AcpSessionAgent,
    AcpSessionAgentInfo, AcpSessionClosing, AcpSessionConfigQuery, AcpSessionConfigs,
    AcpSessionCwd, AcpSessionRuntime, AcpSessionShared, AcpSessionStatusQuery, ApproveAcpTool,
    AuthenticateAcpSession, CancelAcpSession, CloseAcpSession, FindAcpSession, ListAcpSessions,
    RebindAcpSession, RuntimePhase, SendAcpPrompt, SetAcpConfig, SnapshotAcpSession,
    SpawnAcpSession, SubscribeAcpSession,
};

pub(super) struct QueryPlugin;

impl Plugin for QueryPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Read, Phase::Manage)
                .chain()
                .in_set(RuntimePhase::Query),
        )
        .add_systems(Update, (subscribe, read, list).chain().in_set(Phase::Read))
        .add_systems(Update, (rebind, close, reap).chain().in_set(Phase::Manage))
        .add_systems(Shutdown, begin_shutdown)
        .add_systems(ShutdownComplete, shutdown);
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Read,
    Manage,
}

fn subscribe(
    sessions: Query<(&SessionId, &AcpSessionShared)>,
    mut requests: Query<(Entity, &mut SubscribeAcpSession)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut requests {
        let mut receiver = None;
        for (sid, shared) in &sessions {
            if sid.0 == request.sid {
                receiver = Some(shared.0.stream_tx.subscribe());
                break;
            }
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(receiver);
        }
        commands.entity(request_entity).despawn();
    }
}

fn read(
    sessions: Query<(
        Entity,
        &SessionId,
        &AcpSessionShared,
        &AcpAgentName,
        &AcpSessionConfigs,
        &AcpRunState,
        &AcpHistoryReplay,
        Option<&AcpApprovalState>,
    )>,
    transcripts: Query<(&ChildOf, &Order, &AcpMessage), With<AcpTranscriptEntry>>,
    mut snapshots: Query<(Entity, &mut SnapshotAcpSession)>,
    mut agent_infos: Query<(Entity, &mut AcpSessionAgentInfo)>,
    mut config_states: Query<(Entity, &mut AcpSessionConfigQuery)>,
    mut statuses: Query<(Entity, &mut AcpSessionStatusQuery)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut snapshots {
        let mut result = None;
        for (entity, sid, shared, _, _, _, replay, _) in &sessions {
            if sid.0 == request.sid {
                if !replay.active {
                    let messages = Vec::from(AcpTranscripts(&transcripts, entity));
                    result = Some(ServiceMessage::Shared(SharedEvent::AgentMessagesSnapshot {
                        sid: shared.0.sid.clone(),
                        messages,
                    }));
                }
                break;
            }
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(result);
        }
        commands.entity(request_entity).despawn();
    }
    for (request_entity, mut request) in &mut agent_infos {
        let mut result = None;
        for (_, sid, _, agent_name, _, _, _, _) in &sessions {
            if sid.0 == request.sid {
                result = agent_name.0.as_ref().map(|name| {
                    ServiceMessage::Shared(SharedEvent::AcpAgentInfo {
                        sid: sid.0.clone(),
                        name: name.clone(),
                    })
                });
                break;
            }
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(result);
        }
        commands.entity(request_entity).despawn();
    }
    for (request_entity, mut request) in &mut config_states {
        let mut result = None;
        for (_, sid, _, _, configs, _, _, _) in &sessions {
            if sid.0 == request.sid {
                result = Some(ServiceMessage::AcpSessionConfigState {
                    sid: sid.0.clone(),
                    configs: configs.0.clone(),
                });
                break;
            }
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(result);
        }
        commands.entity(request_entity).despawn();
    }
    for (request_entity, mut request) in &mut statuses {
        let mut result = Vec::new();
        for (_, sid, _, _, _, status, _, approval) in &sessions {
            if sid.0 == request.sid {
                result.push(ServiceMessage::Shared(SharedEvent::AgentRunStatusChanged {
                    sid: sid.0.clone(),
                    status: status.0.clone(),
                }));
                if let Some(pending) = approval.and_then(|state| state.0.as_ref()) {
                    result.push(ServiceMessage::Shared(SharedEvent::AgentAwaitingApproval {
                        sid: sid.0.clone(),
                        call_id: pending.call_id.clone(),
                        name: pending.name.clone(),
                        args: pending.args.clone(),
                    }));
                }
                break;
            }
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(result);
        }
        commands.entity(request_entity).despawn();
    }
}

fn list(
    sessions: Query<(
        Entity,
        &SessionId,
        &AcpSessionCwd,
        &AcpSessionAgent,
        &CreatedAt,
        &AcpAgentName,
        &AcpSessionConfigs,
        &AcpRunState,
        &AcpApprovalState,
    )>,
    transcripts: Query<(&ChildOf, &Order, &AcpMessage), With<AcpTranscriptEntry>>,
    mut lists: Query<(Entity, &mut ListAcpSessions)>,
    mut lookups: Query<(Entity, &mut FindAcpSession)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut lists {
        let mut result = Vec::new();
        for (entity, sid, cwd, agent, created_at, name, configs, status, approval) in &sessions {
            let name = name.0.clone().unwrap_or_else(|| agent.0.clone());
            let messages = Vec::from(AcpTranscripts(&transcripts, entity));
            result.push(RemoteSession {
                id: sid.clone(),
                url: format!("{}{}", vmux_api::VmuxRoute::SESSIONS_ROOT, sid.0),
                title: SessionQueryTitle::from((messages.as_slice(), name.as_str())).0,
                name,
                runtime: "acp".to_string(),
                model: configs
                    .0
                    .iter()
                    .find(|config| config.category.as_deref() == Some("model"))
                    .map(|config| config.current_value.clone())
                    .filter(|model| !model.is_empty()),
                cwd: cwd.0.to_string_lossy().into_owned(),
                status: RemoteStatus::from(&status.0),
                approval: approval.0.clone(),
                created_at_ms: created_at.0.max(0) as u64,
            });
        }
        result.sort_by_key(|session| Reverse(session.created_at_ms));
        if let Some(response) = request.response.take() {
            let _ = response.send(result);
        }
        commands.entity(request_entity).despawn();
    }
    for (request_entity, mut request) in &mut lookups {
        let mut result = None;
        for (entity, sid, cwd, agent, created_at, name, configs, status, approval) in &sessions {
            if sid.0 == request.sid {
                let name = name.0.clone().unwrap_or_else(|| agent.0.clone());
                let messages = Vec::from(AcpTranscripts(&transcripts, entity));
                result = Some(RemoteSession {
                    id: sid.clone(),
                    url: format!("{}{}", vmux_api::VmuxRoute::SESSIONS_ROOT, sid.0),
                    title: SessionQueryTitle::from((messages.as_slice(), name.as_str())).0,
                    name,
                    runtime: "acp".to_string(),
                    model: configs
                        .0
                        .iter()
                        .find(|config| config.category.as_deref() == Some("model"))
                        .map(|config| config.current_value.clone())
                        .filter(|model| !model.is_empty()),
                    cwd: cwd.0.to_string_lossy().into_owned(),
                    status: RemoteStatus::from(&status.0),
                    approval: approval.0.clone(),
                    created_at_ms: created_at.0.max(0) as u64,
                });
                break;
            }
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(result);
        }
        commands.entity(request_entity).despawn();
    }
}

fn rebind(
    mut sessions: Query<(&SessionId, &AcpSessionShared, &mut AcpSessionCwd)>,
    mut requests: Query<(Entity, &mut RebindAcpSession)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut requests {
        let mut result = Err("ACP session not found".to_string());
        for (sid, shared, mut session_cwd) in &mut sessions {
            if sid.0 == request.sid {
                let cwd = mem::take(&mut request.cwd);
                result = match cwd
                    .canonicalize()
                    .map_err(|error| format!("invalid workspace directory: {error}"))
                {
                    Ok(canonical) if canonical.is_dir() => {
                        session_cwd.0 = canonical.clone();
                        *shared
                            .0
                            .env
                            .cwd
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner()) = canonical.clone();
                        Ok(canonical)
                    }
                    Ok(_) => Err("workspace path is not a directory".to_string()),
                    Err(error) => Err(error),
                };
                break;
            }
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(result);
        }
        commands.entity(request_entity).despawn();
    }
}

fn close(
    sessions: Query<(Entity, &SessionId, &AcpCloseInput)>,
    mut requests: Query<(Entity, &mut CloseAcpSession)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut requests {
        let mut closed = false;
        for (session_entity, sid, close_input) in &sessions {
            if sid.0 != request.sid {
                continue;
            }
            let _ = close_input.0.send(());
            commands
                .entity(session_entity)
                .remove::<SessionId>()
                .insert(AcpSessionClosing);
            closed = true;
            break;
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(closed);
        }
        commands.entity(request_entity).despawn();
    }
}

fn reap(
    sessions: Query<(Entity, &AsyncTaskHandle), With<AcpSessionClosing>>,
    mut commands: Commands,
) {
    for (entity, task) in &sessions {
        if task.0.as_ref().is_none_or(|handle| handle.is_finished()) {
            commands.entity(entity).despawn();
        }
    }
}

fn begin_shutdown(
    channels: Single<(
        &SpawnReceiver<SpawnAcpSession>,
        &SpawnReceiver<SendAcpPrompt>,
        &SpawnReceiver<ApproveAcpTool>,
        &SpawnReceiver<SetAcpConfig>,
        &SpawnReceiver<AuthenticateAcpSession>,
        &SpawnReceiver<CancelAcpSession>,
    )>,
    tasks: Query<(Entity, &AcpCloseInput), With<AcpSessionShared>>,
    mut commands: Commands,
) {
    let (spawns, prompts, approvals, configs, auths, cancels) = channels.into_inner();
    spawns.close_and_clear();
    prompts.close_and_clear();
    approvals.close_and_clear();
    configs.close_and_clear();
    auths.close_and_clear();
    cancels.close_and_clear();
    for (entity, close_input) in &tasks {
        let _ = close_input.0.send(());
        commands.entity(entity).insert(ShutdownPending);
    }
}

fn shutdown(
    runtime: Single<&AcpSessionRuntime>,
    mut tasks: Query<(Entity, &mut AsyncTaskHandle), With<AcpSessionShared>>,
    mut commands: Commands,
) {
    runtime.0.block_on(async {
        for (entity, mut task) in &mut tasks {
            if let Some(handle) = &task.0 {
                handle.abort();
            }
            let _ = (&mut *task).await;
            commands.entity(entity).despawn();
        }
    });
}

struct SessionQueryTitle(String);

impl SessionQueryTitle {
    const MAX_CHARS: usize = 44;
}

impl From<&str> for SessionQueryTitle {
    fn from(value: &str) -> Self {
        let mut title = String::new();
        let mut count = 0;
        let mut pending_space = false;
        let mut truncated = false;
        for character in value.chars() {
            if character.is_whitespace() {
                pending_space = !title.is_empty();
                continue;
            }
            if character.is_control()
                || matches!(
                    character,
                    '\u{00AD}'
                        | '\u{034F}'
                        | '\u{061C}'
                        | '\u{180E}'
                        | '\u{200B}'
                        | '\u{200E}'..='\u{200F}'
                        | '\u{202A}'..='\u{202E}'
                        | '\u{2060}'..='\u{2064}'
                        | '\u{2066}'..='\u{206F}'
                        | '\u{FEFF}'
                        | '\u{FFF9}'..='\u{FFFB}'
                        | '\u{1BCA0}'..='\u{1BCA3}'
                )
            {
                continue;
            }
            if pending_space {
                if count >= Self::MAX_CHARS {
                    truncated = true;
                    break;
                }
                title.push(' ');
                count += 1;
                pending_space = false;
            }
            if count >= Self::MAX_CHARS {
                truncated = true;
                break;
            }
            title.push(character);
            count += 1;
        }
        if truncated {
            if let Some((start, _)) = title.char_indices().next_back() {
                title.truncate(start);
            }
            title.push('…');
        }
        Self(title)
    }
}

impl From<(&[Message], &str)> for SessionQueryTitle {
    fn from((messages, fallback): (&[Message], &str)) -> Self {
        for message in messages {
            let Message::User { text, .. } = message else {
                continue;
            };
            let title = Self::from(text.as_str());
            if !title.0.is_empty() {
                return title;
            }
        }
        Self::from(fallback)
    }
}
