use std::collections::HashMap;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId, ClientMessage};
use vmux_ecs::agent::AgentRequestGate;
use vmux_ecs::service::{ServiceConnected, ServiceRequest};
use vmux_ecs::{
    Operation, OperationRetained, OperationState, OperationTarget, OperationTargetRevision,
};
use vmux_layout::worktree::{
    CancelCheckout, CheckoutFailed, CheckoutPrepared, CheckoutTargetRevision, CommitCheckout,
    CreateBranchCheckout, CreateCheckout, HoldCheckout, ManagedWorktreeRoot, PreparedCheckout,
};

use super::super::workspace::AgentWorkspaceState;
use super::{
    Actors, AppliedCheckout, BranchIntent, CheckoutFinishSet, CheckoutPrepareSet, CreateIntent,
    PlainReply, WaitingCheckout, WaitingRebind, WorkspaceFailure, WorkspaceResult,
};

pub(super) struct WorkspaceCheckoutPlugin;

impl Plugin for WorkspaceCheckoutPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                submit_create,
                submit_branch,
                retire,
                accept_prepared,
                ApplyDeferred,
                applied,
            )
                .chain()
                .in_set(CheckoutPrepareSet),
        )
        .add_systems(Update, (commit, finish).chain().in_set(CheckoutFinishSet));
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ReadyActivation;

fn submit_create(
    requests: Query<(Entity, &CreateIntent)>,
    root: Option<Res<ManagedWorktreeRoot>>,
    revisions: Query<&CheckoutTargetRevision>,
    mut creates: MessageWriter<CreateCheckout>,
    mut commands: Commands,
) {
    for (operation, input) in &requests {
        let revision = revisions
            .get(input.tab)
            .map_or(1, |current| current.0.wrapping_add(1).max(1));
        let checkout = commands
            .spawn((
                Name::new("Agent generated checkout"),
                Operation::bundle("agent.checkout.create").expect("fixed checkout kind"),
                OperationRetained,
                OperationTarget::new(input.tab),
                OperationTargetRevision(revision),
            ))
            .id();
        creates.write(CreateCheckout {
            operation: checkout,
            directory: input.project.clone(),
            managed_root: root.as_deref().cloned().unwrap_or_default().0,
            slug_hint: input.hint.clone(),
        });
        commands
            .entity(input.tab)
            .insert(CheckoutTargetRevision(revision));
        commands
            .entity(operation)
            .insert(WaitingCheckout {
                checkout,
                tab: input.tab,
                agent: input.agent,
                project: input.project.clone(),
                revision,
            })
            .remove::<CreateIntent>();
    }
}

fn submit_branch(
    requests: Query<(Entity, &BranchIntent)>,
    root: Option<Res<ManagedWorktreeRoot>>,
    revisions: Query<&CheckoutTargetRevision>,
    mut creates: MessageWriter<CreateBranchCheckout>,
    mut commands: Commands,
) {
    for (operation, input) in &requests {
        let revision = revisions
            .get(input.tab)
            .map_or(1, |current| current.0.wrapping_add(1).max(1));
        let checkout = commands
            .spawn((
                Name::new("Agent named checkout"),
                Operation::bundle("agent.checkout.branch").expect("fixed checkout kind"),
                OperationRetained,
                OperationTarget::new(input.tab),
                OperationTargetRevision(revision),
            ))
            .id();
        creates.write(CreateBranchCheckout {
            operation: checkout,
            directory: input.project.clone(),
            managed_root: root.as_deref().cloned().unwrap_or_default().0,
            branch: input.branch.clone(),
        });
        commands
            .entity(input.tab)
            .insert(CheckoutTargetRevision(revision));
        commands
            .entity(operation)
            .insert(WaitingCheckout {
                checkout,
                tab: input.tab,
                agent: input.agent,
                project: input.project.clone(),
                revision,
            })
            .remove::<BranchIntent>();
    }
}

#[allow(clippy::type_complexity)]
fn accept_prepared(
    mut prepared: MessageReader<CheckoutPrepared>,
    resolved: Query<(), With<PreparedCheckout>>,
    requests: Query<
        (Entity, &WaitingCheckout),
        (
            Without<WorkspaceFailure>,
            Without<WaitingRebind>,
            Without<AppliedCheckout>,
            Without<ReadyActivation>,
        ),
    >,
    revisions: Query<&CheckoutTargetRevision>,
    mut commands: Commands,
) {
    for prepared in prepared.read() {
        if !resolved.contains(prepared.operation) {
            continue;
        }
        for (operation, waiting) in &requests {
            if waiting.checkout != prepared.operation {
                continue;
            }
            if !revisions
                .get(waiting.tab)
                .is_ok_and(|revision| revision.0 == waiting.revision)
            {
                commands.entity(operation).insert(WorkspaceFailure(
                    "workspace selection changed before activation".into(),
                ));
                continue;
            }
            commands.entity(operation).insert(ReadyActivation);
        }
    }
}

#[allow(clippy::type_complexity)]
fn applied(
    resolved: Query<&PreparedCheckout>,
    requests: Query<
        (Entity, &WaitingCheckout),
        (
            With<ReadyActivation>,
            Without<WorkspaceFailure>,
            Without<WaitingRebind>,
            Without<AppliedCheckout>,
        ),
    >,
    mut workspace: AgentWorkspaceState,
    mut service: MessageWriter<ServiceRequest>,
    mut holds: MessageWriter<HoldCheckout>,
    connections: Query<(Entity, Ref<ServiceConnected>)>,
    mut commands: Commands,
) {
    for (operation, waiting) in &requests {
        commands.entity(operation).remove::<ReadyActivation>();
        let Ok(checkout) = resolved.get(waiting.checkout) else {
            continue;
        };
        if let Some((session, sid, previous)) = workspace.session(waiting.agent) {
            let directory = checkout.activation.execution_dir.clone();
            let request_id = AgentRequestId::new();
            holds.write(HoldCheckout {
                operation: waiting.checkout,
                owner: operation,
            });
            service.write(ServiceRequest(ClientMessage::RebindAcpWorkspaceWithReply {
                request_id,
                sid: sid.clone(),
                cwd: directory.to_string_lossy().into_owned(),
            }));
            commands.entity(operation).insert(WaitingRebind {
                request_id,
                session,
                sid,
                directory,
                previous,
                returns: 0,
                checkout_root: Some(PathBuf::from(&checkout.activation.metadata.checkout_dir)),
                connection: connections
                    .single()
                    .ok()
                    .map(|(entity, connected)| (entity, connected.last_changed().get())),
            });
            continue;
        }
        match workspace.activate_worktree(
            waiting.tab,
            waiting.agent,
            &waiting.project,
            checkout.activation.clone(),
            &mut commands,
        ) {
            Ok((_, rebind)) => {
                if let Some(message) = rebind {
                    service.write(ServiceRequest(message));
                }
                commands.entity(operation).insert(AppliedCheckout);
            }
            Err(error) => {
                commands.entity(operation).insert(WorkspaceFailure(error));
            }
        }
    }
}

fn retire(
    requests: Query<(
        Entity,
        &AgentRequestGate,
        &WaitingCheckout,
        Has<WaitingRebind>,
    )>,
    actors: Actors,
    revisions: Query<&CheckoutTargetRevision>,
    mut cancels: MessageWriter<CancelCheckout>,
    mut commands: Commands,
) {
    for (operation, gate, waiting, rebind) in &requests {
        if actors
            .resolve(gate.anchor)
            .is_ok_and(|(agent, tab)| agent == waiting.agent && tab == waiting.tab)
            && revisions
                .get(waiting.tab)
                .is_ok_and(|revision| revision.0 == waiting.revision)
        {
            continue;
        }
        if !rebind {
            cancels.write(CancelCheckout {
                operation: waiting.checkout,
            });
        }
        commands.entity(operation).insert(WorkspaceFailure(
            "worktree owner or workspace selection changed".into(),
        ));
    }
}

fn commit(
    requests: Query<&WaitingCheckout, Added<AppliedCheckout>>,
    mut commits: MessageWriter<CommitCheckout>,
) {
    for waiting in &requests {
        commits.write(CommitCheckout {
            operation: waiting.checkout,
            target: waiting.tab,
            revision: waiting.revision,
        });
    }
}

fn finish(
    mut failed: MessageReader<CheckoutFailed>,
    requests: Query<(
        Entity,
        &WaitingCheckout,
        Has<PlainReply>,
        Option<&WorkspaceFailure>,
        Has<WaitingRebind>,
    )>,
    resolved: Query<&PreparedCheckout>,
    states: Query<&OperationState>,
    mut cancels: MessageWriter<CancelCheckout>,
    mut commands: Commands,
) {
    let mut frame_failures = HashMap::new();
    for failure in failed.read() {
        frame_failures.insert(failure.operation, failure.error.clone());
        for (operation, waiting, _, _, _) in &requests {
            if waiting.checkout == failure.operation {
                commands
                    .entity(operation)
                    .insert(WorkspaceFailure(failure.error.clone()));
            }
        }
    }
    for (operation, waiting, plain, error, rebind) in &requests {
        if rebind {
            continue;
        }
        let state = states.get(waiting.checkout).ok();
        let failure_message = error
            .map(|error| error.0.as_str())
            .or_else(|| frame_failures.get(&waiting.checkout).map(String::as_str));
        if let Some(message) = failure_message {
            cancels.write(CancelCheckout {
                operation: waiting.checkout,
            });
            if matches!(
                state,
                Some(OperationState::Pending | OperationState::Running)
            ) {
                continue;
            }
            commands
                .entity(waiting.checkout)
                .try_remove::<OperationRetained>();
            commands
                .entity(operation)
                .insert(WorkspaceResult(AgentCommandResult::Error(
                    message.to_owned(),
                )))
                .remove::<WaitingCheckout>();
            continue;
        }
        match state {
            Some(OperationState::Succeeded) => {
                let Ok(checkout) = resolved.get(waiting.checkout) else {
                    continue;
                };
                let path = checkout
                    .activation
                    .execution_dir
                    .to_string_lossy()
                    .into_owned();
                let text = if plain {
                    path
                } else {
                    format!(
                        "Worktree ready: {path}\nContinue the original request immediately in this directory. Do not stop after setup or search for optional tools."
                    )
                };
                commands
                    .entity(waiting.checkout)
                    .try_remove::<OperationRetained>();
                commands
                    .entity(operation)
                    .insert(WorkspaceResult(AgentCommandResult::Text(text)))
                    .remove::<WaitingCheckout>();
            }
            Some(OperationState::Canceled) => {
                commands
                    .entity(waiting.checkout)
                    .try_remove::<OperationRetained>();
                commands
                    .entity(operation)
                    .insert(WorkspaceResult(AgentCommandResult::Error(
                        "worktree activation was canceled".into(),
                    )))
                    .remove::<WaitingCheckout>();
            }
            Some(OperationState::Failed) | None => {
                commands
                    .entity(waiting.checkout)
                    .try_remove::<OperationRetained>();
                commands
                    .entity(operation)
                    .insert(WorkspaceResult(AgentCommandResult::Error(
                        "worktree activation failed".into(),
                    )))
                    .remove::<WaitingCheckout>();
            }
            Some(OperationState::Pending | OperationState::Running) => {}
        }
    }
}
