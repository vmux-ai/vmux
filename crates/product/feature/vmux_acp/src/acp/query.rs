use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{Commands, Entity, IntoScheduleConfigs, Query, Single};
use vmux_api::protocol::{ServiceMessage, SharedEvent};
use vmux_api::session::{RemoteSession, RemoteStatus};
use vmux_ecs::channel::SpawnReceiver;
use vmux_ecs::service::{Shutdown, ShutdownComplete, ShutdownPending};
use vmux_ecs::{CreatedAt, TokioTask};
use vmux_session::SessionId;

use super::projection::AcpTranscripts;
use super::{
    AcpAgentName, AcpApprovalState, AcpCloseInput, AcpHistoryReplay, AcpRunState, AcpSessionAgent,
    AcpSessionAgentInfo, AcpSessionClosing, AcpSessionConfigRequest, AcpSessionConfigs,
    AcpSessionCwd, AcpSessionRuntime, AcpSessionShared, AcpSessionStatusRequest, ApproveAcpTool,
    AuthenticateAcpSession, CancelAcpSession, CloseAcpSession, FindAcpSession, ListAcpSessions,
    RebindAcpSession, RuntimePhase, SendAcpPrompt, SetAcpConfig, SnapshotAcpSession,
    SpawnAcpSession, SubscribeAcpSession,
};

pub(super) struct QueryPlugin;

impl Plugin for QueryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (subscribe, read, list, rebind, close, reap)
                .chain()
                .in_set(RuntimePhase::Query),
        )
        .add_systems(Shutdown, begin_shutdown)
        .add_systems(ShutdownComplete, shutdown);
    }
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
    transcripts: AcpTranscripts,
    mut snapshots: Query<(Entity, &mut SnapshotAcpSession)>,
    mut agent_infos: Query<(Entity, &mut AcpSessionAgentInfo)>,
    mut config_states: Query<(Entity, &mut AcpSessionConfigRequest)>,
    mut statuses: Query<(Entity, &mut AcpSessionStatusRequest)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut snapshots {
        let mut result = None;
        for (entity, sid, shared, _, _, _, replay, _) in &sessions {
            if sid.0 == request.sid {
                if !replay.active {
                    let messages = transcripts.messages(entity);
                    result = Some(shared.0.snapshot_message(&messages));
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
    transcripts: AcpTranscripts,
    mut lists: Query<(Entity, &mut ListAcpSessions)>,
    mut lookups: Query<(Entity, &mut FindAcpSession)>,
    mut commands: Commands,
) {
    for (request_entity, mut request) in &mut lists {
        let mut result = Vec::new();
        for (entity, sid, cwd, agent, created_at, name, configs, status, approval) in &sessions {
            let name = name.0.clone().unwrap_or_else(|| agent.0.clone());
            let messages = transcripts.messages(entity);
            result.push(RemoteSession {
                id: sid.clone(),
                url: format!("{}{}", vmux_api::VmuxRoute::SESSIONS_ROOT, sid.0),
                title: vmux_session::ConversationTitle::from_messages(&messages, &name),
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
        result.sort_by_key(|session| std::cmp::Reverse(session.created_at_ms));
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
                let messages = transcripts.messages(entity);
                result = Some(RemoteSession {
                    id: sid.clone(),
                    url: format!("{}{}", vmux_api::VmuxRoute::SESSIONS_ROOT, sid.0),
                    title: vmux_session::ConversationTitle::from_messages(&messages, &name),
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
                let cwd = std::mem::take(&mut request.cwd);
                result = match cwd
                    .canonicalize()
                    .map_err(|error| format!("invalid workspace directory: {error}"))
                {
                    Ok(canonical) if canonical.is_dir() => {
                        session_cwd.0 = canonical.clone();
                        shared.0.set_cwd(canonical.clone());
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
    sessions: Query<(Entity, &TokioTask), bevy_ecs::prelude::With<AcpSessionClosing>>,
    mut commands: Commands,
) {
    for (entity, task) in &sessions {
        if vmux_ecs::TokioTaskOps(task).is_finished() {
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
    tasks: Query<(Entity, &AcpCloseInput), bevy_ecs::prelude::With<AcpSessionShared>>,
    mut commands: Commands,
) {
    let (spawns, prompts, approvals, configs, auths, cancels) = channels.into_inner();
    vmux_ecs::channel::SpawnReceiverOps(spawns).close_and_clear();
    vmux_ecs::channel::SpawnReceiverOps(prompts).close_and_clear();
    vmux_ecs::channel::SpawnReceiverOps(approvals).close_and_clear();
    vmux_ecs::channel::SpawnReceiverOps(configs).close_and_clear();
    vmux_ecs::channel::SpawnReceiverOps(auths).close_and_clear();
    vmux_ecs::channel::SpawnReceiverOps(cancels).close_and_clear();
    for (entity, close_input) in &tasks {
        let _ = close_input.0.send(());
        commands.entity(entity).insert(ShutdownPending);
    }
}

fn shutdown(
    runtime: Single<&AcpSessionRuntime>,
    mut tasks: Query<(Entity, &mut TokioTask), bevy_ecs::prelude::With<AcpSessionShared>>,
    mut commands: Commands,
) {
    runtime.0.block_on(async {
        for (entity, mut task) in &mut tasks {
            vmux_ecs::TokioTaskOps(&task).abort();
            let _ = vmux_ecs::TokioTaskMut(&mut task).join().await;
            commands.entity(entity).despawn();
        }
    });
}
