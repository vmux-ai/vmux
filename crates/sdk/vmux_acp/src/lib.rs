use std::collections::HashSet;
use std::future::IntoFuture;
use std::mem;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::task::Waker;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ApplyDeferred, Commands, Component, Entity, IntoScheduleConfigs, Name, Query, Single,
    SystemSet, Without,
};
use tokio::process::Command;
use tokio::runtime::Handle;
use tokio::sync::{broadcast, mpsc, oneshot};
use vmux_api::protocol::{AgentAttachment, AgentRunStatus, ApprovalDecision, ServiceMessage};
use vmux_api::session::{RemoteSession, SessionId};
use vmux_ecs::channel::SpawnSender;
use vmux_ecs::{AsyncTaskHandle, CreatedAt, ProcessId};
use vmux_process::{IsolatedConfiguration, LoginShellEnvironment, Runtime};

pub use self::catalog::{CatalogRequest, CatalogResult};
use self::platform::AgentCommand;
use self::projection::{AcpProjectionOrder, AcpProjectionPlugin};
pub use self::session::{
    ApproveTool, CancelSession, CloseSession, FindSession, ListSessions, SendPrompt, SetConfig,
    SpawnSession,
};
pub use self::session_queries::{
    AgentInfoSession, AuthenticateSession, ConfigStateSession, RebindSessionCwd, SnapshotSession,
    StatusSession, SubscribeSession,
};
pub use self::state::SessionWaker;
pub(crate) use self::state::{
    AcpAgentName, AcpApprovalState, AcpHistoryReplay, AcpProjectionEvent, AcpRunState,
    AcpSelectionSnapshot, AcpSessionConfigs, AcpSessionCwd, AcpSessionShared,
};
use self::transport::{
    AcpApprovalCommand, AcpConfigCommand, AcpMcpServers, AcpProjectionSenders, AcpPromptCommand,
    AcpShared, AcpTransport, AcpTransportInputs,
};

mod agent_process;
mod catalog;
pub mod executable;
mod platform;
mod projection;
mod query;
mod route;
mod session;
mod session_queries;
mod state;
mod transport;
mod workspace;

pub struct AcpPlugin;

impl Plugin for AcpPlugin {
    fn build(&self, app: &mut App) {
        Sessions::add_channels(app);
        app.add_plugins((
            AcpProjectionPlugin,
            route::RoutePlugin,
            query::QueryPlugin,
            state::StatePlugin,
        ))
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
        .add_systems(
            Update,
            (retire_stale, ApplyDeferred, spawn)
                .chain()
                .in_set(RuntimePhase::Spawn),
        )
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
pub struct Sessions {
    spawns: SpawnSender<SpawnAcpSession>,
    prompts: SpawnSender<SendAcpPrompt>,
    approvals: SpawnSender<ApproveAcpTool>,
    configs: SpawnSender<SetAcpConfig>,
    auths: SpawnSender<AuthenticateAcpSession>,
    cancels: SpawnSender<CancelAcpSession>,
    subscriptions: SpawnSender<SubscribeAcpSession>,
    snapshots: SpawnSender<SnapshotAcpSession>,
    agent_infos: SpawnSender<AcpSessionAgentInfo>,
    config_states: SpawnSender<AcpSessionConfigQuery>,
    statuses: SpawnSender<AcpSessionStatusQuery>,
    lists: SpawnSender<ListAcpSessions>,
    lookups: SpawnSender<FindAcpSession>,
    rebinds: SpawnSender<RebindAcpSession>,
    closes: SpawnSender<CloseAcpSession>,
}

#[derive(Component)]
pub struct SessionRuntime(pub Handle);

#[derive(Component)]
pub struct SessionWake(pub Waker);

#[derive(Component)]
struct SpawnAcpSession {
    sid: String,
    agent_id: String,
    command: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
    cwd: PathBuf,
    anchor: ProcessId,
    processes: Runtime,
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
struct AcpSessionConfigQuery {
    sid: String,
    response: Option<oneshot::Sender<Option<ServiceMessage>>>,
}

#[derive(Component)]
struct AcpSessionStatusQuery {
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
#[component(storage = "SparseSet")]
struct AcpStartupReady;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct AcpStartupFailed;

#[derive(Component)]
struct AcpSessionAgent(String);

#[derive(Component)]
#[component(storage = "SparseSet")]
struct AcpSessionClosing;

fn retire_stale(
    sessions: Query<(
        Entity,
        &SessionId,
        &AsyncTaskHandle,
        Option<&AcpStartupFailed>,
        Option<&AcpCloseInput>,
    )>,
    requests: Query<&SpawnAcpSession>,
    mut commands: Commands,
) {
    for (entity, sid, task, startup_failed, close_input) in &sessions {
        if requests.iter().any(|request| request.sid == sid.0)
            && (startup_failed.is_some()
                || task.0.as_ref().is_none_or(|handle| handle.is_finished()))
        {
            if let Some(close_input) = close_input {
                let _ = close_input.0.send(());
            }
            commands
                .entity(entity)
                .remove::<SessionId>()
                .insert(AcpSessionClosing);
        }
    }
}

fn spawn(
    runtime: Single<&SessionRuntime>,
    wake: Single<&SessionWake>,
    sessions: Query<&SessionId, Without<AcpSessionClosing>>,
    mut requests: Query<(Entity, &mut SpawnAcpSession)>,
    mut commands: Commands,
) {
    let mut session_ids: HashSet<String> = sessions.iter().map(|sid| sid.0.clone()).collect();
    for (request_entity, mut request) in &mut requests {
        if !session_ids.contains(&request.sid) {
            let (prompt_tx, prompts) = mpsc::unbounded_channel();
            let (approval_tx, approvals) = mpsc::unbounded_channel();
            let (config_tx, configs) = mpsc::unbounded_channel();
            let (auth_tx, auths) = mpsc::unbounded_channel();
            let (cancel_tx, cancels) = mpsc::unbounded_channel();
            let (close_tx, closes) = mpsc::unbounded_channel();
            let (projection, projection_inboxes) =
                AcpProjectionSenders::open_with_waker(wake.0.clone());
            let (stream_tx, _) = broadcast::channel(256);
            let cwd = mem::take(&mut request.cwd);
            let shared = Arc::new(AcpShared::from((
                request.sid.clone(),
                cwd.clone(),
                request.anchor,
                stream_tx,
                request.processes.clone(),
                projection,
            )));
            let replay_pending = request.resume.is_some();
            let env = mem::take(&mut request.env);
            let mcp_servers = mem::take(&mut request.mcp_servers);
            let profile = mcp_servers.profile.clone().or_else(|| {
                env.iter()
                    .rev()
                    .find(|(key, _)| key == "VMUX_PROFILE")
                    .map(|(_, value)| value.clone())
            });
            let command = mem::take(&mut request.command);
            let args = mem::take(&mut request.args);
            let std_cmd = AgentCommand::from((command.as_str(), args.as_slice(), env.as_slice())).0;
            let mut launch = Command::from(std_cmd);
            let _ = LoginShellEnvironment::from(launch.as_std_mut());
            launch
                .envs(env)
                .current_dir(&cwd)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let _ = IsolatedConfiguration::from(launch.as_std_mut());
            let inputs = AcpTransportInputs {
                prompts,
                approvals,
                configs,
                auths,
                cancels,
                closes,
            };
            let task = runtime.0.spawn(
                AcpTransport {
                    launch,
                    profile,
                    mcp_servers,
                    resume: request.resume.take(),
                    shared: Arc::clone(&shared),
                    inputs,
                }
                .into_future(),
            );
            let channels = (
                AcpPromptInput(prompt_tx),
                AcpApprovalInput(approval_tx),
                AcpConfigInput(config_tx),
                AcpAuthInput(auth_tx),
                AcpCancelInput(cancel_tx),
                AcpCloseInput(close_tx),
            );
            commands.spawn((
                Name::new(format!("ACP session {}", request.sid)),
                SessionId(request.sid.clone()),
                channels,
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
                CreatedAt(vmux_ecs::UnixMillis::now().0),
                AsyncTaskHandle::from(task),
            ));
            session_ids.insert(request.sid.clone());
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(());
        }
        commands.entity(request_entity).despawn();
    }
}

#[cfg(test)]
mod tests;
