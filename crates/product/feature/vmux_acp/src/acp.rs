use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::task::Waker;

use bevy_app::{App, Update};
use bevy_ecs::prelude::{
    ApplyDeferred, Commands, Component, Entity, IntoScheduleConfigs, Name, On, Query, Single,
    SystemSet,
};
use tokio::runtime::Handle;
use tokio::sync::{broadcast, mpsc, oneshot};
use vmux_api::protocol::{
    AgentAttachment, AgentRunStatus, ApprovalDecision, ServiceMessage, SharedEvent,
};
use vmux_api::session::RemoteSession;
use vmux_ecs::channel::{ChannelReceived, SpawnSender};
use vmux_ecs::{CreatedAt, ProcessId, TokioTask};
use vmux_process::ProcessRuntime;
use vmux_session::SessionId;

use self::projection::{AcpProjectionOrder, AcpProjectionPlugin};
pub(crate) use self::state::{
    AcpAgentName, AcpApprovalState, AcpHistoryReplay, AcpProjectionEvent, AcpRunState,
    AcpSelectionSnapshot, AcpSessionConfigs, AcpSessionCwd, AcpSessionShared, AcpWake,
};
use crate::driver::acp::{
    AcpApprovalCommand, AcpConfigCommand, AcpDriver, AcpDriverInputs, AcpMcpServers,
    AcpProjectionSenders, AcpPromptCommand, AcpShared,
};

pub(crate) mod agent_process;
pub(crate) mod projection;
mod query;
mod route;
mod session;
mod session_queries;
mod state;
pub(crate) mod workspace;

pub(crate) struct AcpRuntimePlugin;

impl bevy_app::Plugin for AcpRuntimePlugin {
    fn build(&self, app: &mut App) {
        AcpSessions::add_channels(app);
        app.add_plugins((AcpProjectionPlugin, route::RoutePlugin, query::QueryPlugin))
            .add_observer(project_event)
            .configure_sets(
                Update,
                (
                    RuntimePhase::Spawn,
                    RuntimePhase::ApplySpawn,
                    RuntimePhase::Route,
                    RuntimePhase::ApplyRoute,
                    RuntimePhase::Query,
                )
                    .chain(),
            )
            .add_systems(Update, spawn.in_set(RuntimePhase::Spawn))
            .add_systems(Update, ApplyDeferred.in_set(RuntimePhase::ApplySpawn))
            .add_systems(Update, ApplyDeferred.in_set(RuntimePhase::ApplyRoute));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RuntimePhase {
    Spawn,
    ApplySpawn,
    Route,
    ApplyRoute,
    Query,
}

#[vmux_ecs::channels]
#[derive(Clone)]
pub struct AcpSessions {
    spawns: SpawnSender<SpawnAcpSession>,
    prompts: SpawnSender<SendAcpPrompt>,
    approvals: SpawnSender<ApproveAcpTool>,
    configs: SpawnSender<SetAcpConfig>,
    auths: SpawnSender<AuthenticateAcpSession>,
    cancels: SpawnSender<CancelAcpSession>,
    subscriptions: SpawnSender<SubscribeAcpSession>,
    snapshots: SpawnSender<SnapshotAcpSession>,
    agent_infos: SpawnSender<AcpSessionAgentInfo>,
    config_states: SpawnSender<AcpSessionConfigRequest>,
    statuses: SpawnSender<AcpSessionStatusRequest>,
    lists: SpawnSender<ListAcpSessions>,
    lookups: SpawnSender<FindAcpSession>,
    rebinds: SpawnSender<RebindAcpSession>,
    closes: SpawnSender<CloseAcpSession>,
}

#[derive(Component)]
struct AcpSessionRuntime(Handle);

#[derive(Component)]
struct AcpSessionWake(Waker);

#[derive(Component)]
struct SpawnAcpSession {
    sid: String,
    agent_id: String,
    command: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
    cwd: PathBuf,
    anchor: ProcessId,
    processes: ProcessRuntime,
    mcp_servers: AcpMcpServers,
    resume: Option<String>,
    response: Option<oneshot::Sender<()>>,
}

#[derive(Component)]
struct SendAcpPrompt {
    sid: String,
    text: String,
    context: Option<String>,
    attachments: Vec<AgentAttachment>,
    preferred_mode: Option<String>,
    response: Option<oneshot::Sender<bool>>,
}

#[derive(Component)]
struct ApproveAcpTool {
    sid: String,
    call_id: String,
    decision: ApprovalDecision,
    response: Option<oneshot::Sender<bool>>,
}

#[derive(Component)]
struct SetAcpConfig {
    sid: String,
    request_id: u64,
    config_id: Option<String>,
    value: String,
    response: Option<oneshot::Sender<bool>>,
}

#[derive(Component)]
struct AuthenticateAcpSession {
    sid: String,
    method_id: String,
    response: Option<oneshot::Sender<bool>>,
}

#[derive(Component)]
struct CancelAcpSession {
    sid: String,
    response: Option<oneshot::Sender<bool>>,
}

#[derive(Component)]
struct SubscribeAcpSession {
    sid: String,
    response: Option<oneshot::Sender<Option<broadcast::Receiver<ServiceMessage>>>>,
}

#[derive(Component)]
struct SnapshotAcpSession {
    sid: String,
    response: Option<oneshot::Sender<Option<ServiceMessage>>>,
}

#[derive(Component)]
struct AcpSessionAgentInfo {
    sid: String,
    response: Option<oneshot::Sender<Option<ServiceMessage>>>,
}

#[derive(Component)]
struct AcpSessionConfigRequest {
    sid: String,
    response: Option<oneshot::Sender<Option<ServiceMessage>>>,
}

#[derive(Component)]
struct AcpSessionStatusRequest {
    sid: String,
    response: Option<oneshot::Sender<Vec<ServiceMessage>>>,
}

#[derive(Component)]
struct ListAcpSessions {
    response: Option<oneshot::Sender<Vec<RemoteSession>>>,
}

#[derive(Component)]
struct FindAcpSession {
    sid: String,
    response: Option<oneshot::Sender<Option<RemoteSession>>>,
}

#[derive(Component)]
struct RebindAcpSession {
    sid: String,
    cwd: PathBuf,
    response: Option<oneshot::Sender<Result<PathBuf, String>>>,
}

#[derive(Component)]
struct CloseAcpSession {
    sid: String,
    response: Option<oneshot::Sender<bool>>,
}

#[derive(Component)]
struct AcpPromptInput(mpsc::UnboundedSender<AcpPromptCommand>);

#[derive(Component)]
struct AcpApprovalInput(mpsc::UnboundedSender<AcpApprovalCommand>);

#[derive(Component)]
struct AcpConfigInput(mpsc::UnboundedSender<AcpConfigCommand>);

#[derive(Component)]
struct AcpAuthInput(mpsc::UnboundedSender<String>);

#[derive(Component)]
struct AcpCancelInput(mpsc::UnboundedSender<()>);

#[derive(Component)]
struct AcpCloseInput(mpsc::UnboundedSender<()>);

#[derive(Component)]
struct AcpStartupReady;

#[derive(Component)]
struct AcpStartupFailed;

#[derive(Component)]
struct AcpSessionAgent(String);

#[derive(Component)]
struct AcpSessionClosing;

fn spawn(
    runtime: Single<&AcpSessionRuntime>,
    wake: Single<&AcpSessionWake>,
    sessions: Query<(
        Entity,
        &SessionId,
        &TokioTask,
        Option<&AcpStartupFailed>,
        Option<&AcpCloseInput>,
    )>,
    mut requests: Query<(Entity, &mut SpawnAcpSession)>,
    mut commands: Commands,
) {
    let mut session_ids = HashSet::new();
    for (entity, sid, task, startup_failed, close_input) in &sessions {
        if requests.iter().any(|(_, request)| request.sid == sid.0)
            && (startup_failed.is_some() || vmux_ecs::TokioTaskOps(task).is_finished())
        {
            if let Some(close_input) = close_input {
                let _ = close_input.0.send(());
            }
            commands
                .entity(entity)
                .remove::<SessionId>()
                .insert(AcpSessionClosing);
        } else {
            session_ids.insert(sid.0.clone());
        }
    }
    for (request_entity, mut request) in &mut requests {
        if !session_ids.contains(&request.sid) {
            let (prompt_tx, prompt_rx) = mpsc::unbounded_channel();
            let (approval_tx, approval_rx) = mpsc::unbounded_channel();
            let (config_tx, config_rx) = mpsc::unbounded_channel();
            let (auth_tx, auth_rx) = mpsc::unbounded_channel();
            let (cancel_tx, cancel_rx) = mpsc::unbounded_channel();
            let (close_tx, close_rx) = mpsc::unbounded_channel();
            let (projection, projection_inboxes) =
                AcpProjectionSenders::open_with_waker(wake.0.clone());
            let (stream_tx, _) = broadcast::channel(256);
            let cwd = std::mem::take(&mut request.cwd);
            let shared = Arc::new(AcpShared::with_projection(
                request.sid.clone(),
                cwd.clone(),
                request.anchor,
                stream_tx,
                request.processes.clone(),
                projection,
            ));
            let replay_pending = request.resume.is_some();
            let task = runtime.0.spawn(AcpDriver::run(
                std::mem::take(&mut request.command),
                std::mem::take(&mut request.args),
                std::mem::take(&mut request.env),
                std::mem::take(&mut request.mcp_servers),
                request.resume.take(),
                Arc::clone(&shared),
                AcpDriverInputs {
                    prompts: prompt_rx,
                    approvals: approval_rx,
                    configs: config_rx,
                    auths: auth_rx,
                    cancels: cancel_rx,
                    closes: close_rx,
                },
            ));
            commands.spawn((
                Name::new(format!("ACP session {}", request.sid)),
                SessionId(request.sid.clone()),
                (
                    AcpPromptInput(prompt_tx),
                    AcpApprovalInput(approval_tx),
                    AcpConfigInput(config_tx),
                    AcpAuthInput(auth_tx),
                    AcpCancelInput(cancel_tx),
                    AcpCloseInput(close_tx),
                ),
                AcpSessionShared(shared),
                AcpSessionCwd(cwd),
                AcpProjectionOrder::default(),
                projection_inboxes,
                AcpAgentName::default(),
                AcpSessionConfigs::default(),
                AcpRunState(AgentRunStatus::Starting),
                AcpApprovalState::default(),
                AcpHistoryReplay {
                    active: replay_pending,
                },
                AcpSessionAgent(request.agent_id.clone()),
                CreatedAt::now(),
                TokioTask::new(task),
            ));
            session_ids.insert(request.sid.clone());
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(());
        }
        commands.entity(request_entity).despawn();
    }
}

type ProjectionSessions<'w, 's> = Query<
    'w,
    's,
    (
        &'static SessionId,
        &'static AcpSessionShared,
        &'static mut AcpAgentName,
        &'static mut AcpSessionConfigs,
        &'static mut AcpRunState,
        &'static mut AcpApprovalState,
    ),
>;

fn project_event(
    mut trigger: On<ChannelReceived<AcpProjectionEvent>>,
    mut sessions: ProjectionSessions,
    mut commands: Commands,
) {
    let handled = matches!(
        vmux_ecs::channel::ChannelReceivedOps(trigger.event()).get(),
        Some(
            AcpProjectionEvent::AgentInfo(_)
                | AcpProjectionEvent::ConfigState(_)
                | AcpProjectionEvent::SelectedConfig(_)
                | AcpProjectionEvent::Status(_)
                | AcpProjectionEvent::ApprovalRequested(_)
                | AcpProjectionEvent::ApprovalResolved(_)
                | AcpProjectionEvent::SelectionSnapshot(_)
                | AcpProjectionEvent::Startup(_)
        )
    );
    if !handled {
        return;
    }
    let entity = trigger.event().entity;
    let Some(event) = vmux_ecs::channel::ChannelReceivedMut(trigger.event_mut()).take() else {
        return;
    };
    if let AcpProjectionEvent::Startup(ready) = event {
        if ready {
            commands
                .entity(entity)
                .remove::<AcpStartupFailed>()
                .insert(AcpStartupReady);
        } else {
            commands
                .entity(entity)
                .remove::<AcpStartupReady>()
                .insert(AcpStartupFailed);
        }
        return;
    }
    let Ok((sid, shared, mut agent_name, mut configs, mut run_state, mut approval)) =
        sessions.get_mut(entity)
    else {
        return;
    };
    match event {
        AcpProjectionEvent::AgentInfo(name) => {
            agent_name.0 = Some(name.clone());
            shared
                .0
                .emit(ServiceMessage::Shared(SharedEvent::AcpAgentInfo {
                    sid: sid.0.clone(),
                    name,
                }));
        }
        AcpProjectionEvent::ConfigState(input) => {
            if !state::AcpSessionConfigsMut(&mut configs).apply_state(input) {
                return;
            }
            shared.0.emit(ServiceMessage::AcpSessionConfigState {
                sid: sid.0.clone(),
                configs: configs.0.clone(),
            });
        }
        AcpProjectionEvent::SelectedConfig(input) => {
            if !state::AcpSessionConfigsMut(&mut configs).apply_selected(input) {
                return;
            }
            shared.0.emit(ServiceMessage::AcpSessionConfigState {
                sid: sid.0.clone(),
                configs: configs.0.clone(),
            });
        }
        AcpProjectionEvent::Status(status) => {
            state::AcpRunStateMut(&mut run_state).apply(&sid.0, status, &mut approval, &shared.0);
        }
        AcpProjectionEvent::ApprovalRequested(next) => {
            state::AcpApprovalStateMut(&mut approval).request(&sid.0, next, &shared.0);
        }
        AcpProjectionEvent::ApprovalResolved(call_id) => {
            state::AcpApprovalStateMut(&mut approval).resolve(&sid.0, call_id, &shared.0);
        }
        AcpProjectionEvent::SelectionSnapshot(response) => {
            let _ = response.send(AcpSelectionSnapshot {
                configs: configs.0.clone(),
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
