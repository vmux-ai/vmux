use std::collections::HashSet;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{
    AgentCommandResult, AgentPayload, AgentRequestId, ClientMessage, ProcessId,
};
use vmux_contract::agent::{
    AgentRequestAvailable, AgentRequestBlocked, AgentRequestCanceled, AgentRequestDispatchSet,
    AgentRequestGate, AgentRequestGateFailed, AgentRequestInput, AgentRequestPrerequisiteSet,
    AgentRequestReleaseSet, CommandOrigin, PendingAgentInput,
};
use vmux_ecs::{DomainSet, PipelinePlugin};
use vmux_transport::{ServiceInbound, ServiceMessageSet, ServiceRequest};

use super::agent::{
    AgentChooseWorkspace, AgentChooseWorkspaceAtPath, AgentCreateWorktree,
    AgentCreateWorktreeOnBranch, AgentPrepareWorktree,
};
use activation::WorkspaceActivationPlugin;
use checkout::WorkspaceCheckoutPlugin;
use intake::WorkspaceIntakePlugin;

mod activation;
mod checkout;
mod intake;
#[cfg(test)]
mod tests;

pub(super) struct AgentWorkspaceRequestPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct AgentWorkspaceRequestSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct IntakeSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CheckoutPrepareSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ActivationSyncSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CheckoutFinishSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct DirectoryFinishSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ReplySet;

impl Plugin for AgentWorkspaceRequestPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_message::<AgentRequestInput>()
            .add_message::<AgentRequestBlocked>()
            .add_message::<ServiceRequest>()
            .add_message::<ServiceInbound>()
            .configure_sets(
                Update,
                (
                    IntakeSet,
                    CheckoutPrepareSet,
                    ActivationSyncSet,
                    CheckoutFinishSet,
                    DirectoryFinishSet,
                    ReplySet,
                )
                    .chain()
                    .in_set(AgentWorkspaceRequestSet)
                    .in_set(AgentRequestPrerequisiteSet)
                    .in_set(DomainSet::Command)
                    .after(ServiceMessageSet)
                    .after(vmux_ecs::LayoutSet::TabDirectoryRebind),
            )
            .add_plugins((
                WorkspaceIntakePlugin,
                WorkspaceCheckoutPlugin,
                WorkspaceActivationPlugin,
            ))
            .add_systems(
                Update,
                (cancel_queued, accept)
                    .chain()
                    .before(AgentRequestDispatchSet)
                    .after(AgentRequestReleaseSet),
            )
            .add_systems(Update, reply.in_set(ReplySet));
    }
}

#[derive(Component)]
struct WorkspaceOperation;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct WaitingCheckout {
    checkout: Entity,
    tab: Entity,
    agent: Entity,
    project: PathBuf,
    revision: u64,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct PendingDirectory {
    agent: Entity,
    tab: Entity,
    project: PathBuf,
    directory: PathBuf,
    previous_startup: Option<String>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct WaitingRebind {
    request_id: AgentRequestId,
    session: Entity,
    sid: String,
    directory: PathBuf,
    previous: PathBuf,
    returns: u8,
    checkout_root: Option<PathBuf>,
    connection: Option<(Entity, u32)>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ObservedRebind {
    directory: PathBuf,
    error: Option<String>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ReturnRebind;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ReturningRebind;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct PlainReply;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct AppliedCheckout;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct WorkspaceFailure(String);

#[derive(Component)]
struct PrepareInput(AgentPrepareWorktree);

#[derive(Component)]
struct CreateInput(AgentCreateWorktree);

#[derive(Component)]
struct NamedInput(AgentCreateWorktreeOnBranch);

#[derive(Component)]
struct ChoiceInput(WorkspaceChoice);

#[derive(Component)]
struct CandidateIntent {
    agent: Entity,
    tab: Entity,
    project: PathBuf,
}

#[derive(Component)]
struct CreateIntent {
    tab: Entity,
    agent: Entity,
    project: PathBuf,
    hint: String,
}

#[derive(Component)]
struct BranchIntent {
    tab: Entity,
    agent: Entity,
    project: PathBuf,
    branch: String,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct WorkspaceOutcome(AgentCommandResult);

#[derive(bevy_ecs::system::SystemParam)]
struct Actors<'w, 's> {
    terms: Query<'w, 's, (Entity, &'static ProcessId, &'static ChildOf)>,
    parents: Query<'w, 's, &'static ChildOf>,
    tabs: Query<'w, 's, Entity, With<vmux_contract::layout::tab::Tab>>,
}

impl Actors<'_, '_> {
    fn resolve(&self, anchor: ProcessId) -> Result<(Entity, Entity), String> {
        for (agent, process, parent) in &self.terms {
            if *process != anchor {
                continue;
            }
            let mut current = parent.parent();
            loop {
                if self.tabs.contains(current) {
                    return Ok((agent, current));
                }
                current = self
                    .parents
                    .get(current)
                    .map_err(|_| "no tab for agent".to_string())?
                    .parent();
            }
        }
        Err("agent pane not found".into())
    }
}

fn accept(
    mut requests: PopulatedMessageReader<AgentRequestAvailable>,
    pending: Query<&PendingAgentInput>,
    gates: Query<&AgentRequestGate>,
    mut commands: Commands,
) {
    let mut accepted = HashSet::new();
    for available in requests.read() {
        let Ok(pending) = pending.get(available.0) else {
            continue;
        };
        let request = &pending.0;
        let Some(anchor) = WorkspaceChoice::request_anchor(request) else {
            continue;
        };
        let sid = match &request.origin {
            CommandOrigin::Agent { sid, .. } => sid.clone(),
            _ => None,
        };
        if gates.iter().any(|gate| {
            gate.anchor == anchor
                || sid
                    .as_ref()
                    .is_some_and(|sid| gate.sid.as_ref() == Some(sid))
        }) || !accepted.insert(anchor)
        {
            continue;
        }
        let mut operation = commands.spawn((
            Name::new("Agent workspace prerequisite"),
            WorkspaceOperation,
            vmux_ecs::OperationBundle::try_new("agent.workspace")
                .expect("fixed workspace kind")
                .running(),
            AgentRequestGate {
                anchor,
                sid,
                request_id: request.request_id,
                active: false,
            },
        ));
        if let Ok(choice) = WorkspaceChoice::try_from(request) {
            operation.insert(ChoiceInput(choice));
        } else if let Ok(AgentPayload(Some(payload))) =
            AgentPayload::<Option<AgentPrepareWorktree>>::try_from(&request.request)
        {
            operation.insert(PrepareInput(payload));
        } else if let Ok(AgentPayload(Some(payload))) =
            AgentPayload::<Option<AgentCreateWorktree>>::try_from(&request.request)
        {
            operation.insert(CreateInput(payload));
        } else if let Ok(AgentPayload(Some(payload))) =
            AgentPayload::<Option<AgentCreateWorktreeOnBranch>>::try_from(&request.request)
        {
            operation.insert(NamedInput(payload));
        }
    }
}

fn cancel_queued(
    mut canceled: PopulatedMessageReader<AgentRequestCanceled>,
    operations: Query<(Entity, &AgentRequestGate), With<WorkspaceOperation>>,
    mut commands: Commands,
) {
    for canceled in canceled.read() {
        for (operation, gate) in &operations {
            if gate.active || gate.request_id != canceled.0 {
                continue;
            }
            commands
                .entity(operation)
                .insert(vmux_ecs::OperationState::Canceled)
                .remove::<(
                    AgentRequestGate,
                    WorkspaceOperation,
                    PrepareInput,
                    CreateInput,
                    NamedInput,
                    ChoiceInput,
                )>();
        }
    }
}

struct WorkspaceChoice {
    anchor: ProcessId,
    path: Option<String>,
}

impl WorkspaceChoice {
    fn request_anchor(request: &AgentRequestInput) -> Option<ProcessId> {
        if let Ok(AgentPayload(Some(command))) =
            AgentPayload::<Option<AgentCreateWorktree>>::try_from(&request.request)
        {
            Some(command.anchor)
        } else if let Ok(command) = Self::try_from(request) {
            Some(command.anchor)
        } else if let Ok(AgentPayload(Some(command))) =
            AgentPayload::<Option<AgentPrepareWorktree>>::try_from(&request.request)
        {
            Some(command.anchor)
        } else if let Ok(AgentPayload(Some(command))) =
            AgentPayload::<Option<AgentCreateWorktreeOnBranch>>::try_from(&request.request)
        {
            Some(command.anchor)
        } else {
            None
        }
    }
}

impl TryFrom<&AgentRequestInput> for WorkspaceChoice {
    type Error = ();

    fn try_from(request: &AgentRequestInput) -> Result<Self, Self::Error> {
        if let Ok(AgentPayload(Some(command))) =
            AgentPayload::<Option<AgentChooseWorkspace>>::try_from(&request.request)
        {
            return Ok(Self {
                anchor: command.anchor,
                path: None,
            });
        }
        let command =
            AgentPayload::<Option<AgentChooseWorkspaceAtPath>>::try_from(&request.request)
                .ok()
                .and_then(|payload| payload.0)
                .ok_or(())?;
        Ok(Self {
            anchor: command.anchor,
            path: Some(command.path),
        })
    }
}

fn reply(
    requests: Populated<(Entity, &AgentRequestGate, &WorkspaceOutcome)>,
    mut service: MessageWriter<ServiceRequest>,
    mut blocked: MessageWriter<AgentRequestBlocked>,
    mut failures: MessageWriter<AgentRequestGateFailed>,
    mut commands: Commands,
) {
    for (operation, gate, result) in &requests {
        if matches!(result.0, AgentCommandResult::Error(_)) {
            let reason = "Skipped because worktree activation did not complete.".to_string();
            blocked.write(AgentRequestBlocked {
                anchor: gate.anchor,
                reason: reason.clone(),
            });
            failures.write(AgentRequestGateFailed {
                anchor: gate.anchor,
                reason,
            });
        }
        service.write(ServiceRequest(ClientMessage::AgentCommandResponse {
            request_id: gate.request_id,
            result: result.0.clone(),
        }));
        let state = if matches!(result.0, AgentCommandResult::Error(_)) {
            vmux_ecs::OperationState::Failed
        } else {
            vmux_ecs::OperationState::Succeeded
        };
        commands.entity(operation).insert(state).remove::<(
            AgentRequestGate,
            WorkspaceOutcome,
            WorkspaceOperation,
        )>();
    }
}
