use std::collections::HashMap;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId, ClientMessage, ProcessId};
use vmux_contract::agent::AgentRequestGate;
use vmux_contract::layout::tab::{Tab, TabDirDecided, TabWorkspace, TabWorktreeUnavailable};
use vmux_contract::session::{Session, SessionId};
use vmux_ecs::{
    Cwd, EntityTarget, EntityTargetOps, OperationBundle, OperationRetained, OperationState,
    OperationTarget, OperationTargetRevision,
};
use vmux_git::worktree::{
    CancelCheckout, CheckoutFailed, CheckoutPrepared, CheckoutTargetRevision, CommitCheckout,
    CreateBranchCheckout, CreateCheckout, GeneratedTabName, HoldCheckout, ManagedWorktreeRoot,
    PreparedCheckout,
};
use vmux_transport::{ServiceConnected, ServiceRequest};

use super::super::workspace::{PendingProject, RepositoryNeedsWorktree};
use super::{
    AppliedCheckout, BranchIntent, CheckoutFinishSet, CheckoutPrepareSet, CreateIntent, PlainReply,
    WaitingCheckout, WaitingRebind, WorkspaceFailure, WorkspaceOutcome,
};

pub(super) struct WorkspaceCheckoutPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CheckoutPreparePhase {
    Intake,
    Activate,
}

impl Plugin for WorkspaceCheckoutPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (CheckoutPreparePhase::Intake, CheckoutPreparePhase::Activate)
                .chain()
                .in_set(CheckoutPrepareSet),
        )
        .add_systems(
            Update,
            (submit_create, submit_branch, retire, accept_prepared)
                .chain()
                .in_set(CheckoutPreparePhase::Intake),
        )
        .add_systems(
            Update,
            (ApplyDeferred, start_rebind, ApplyDeferred, activate_direct)
                .chain()
                .in_set(CheckoutPreparePhase::Activate),
        )
        .add_systems(Update, (commit, finish).chain().in_set(CheckoutFinishSet));
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ReadyActivation;

fn submit_create(
    requests: Query<(Entity, &CreateIntent)>,
    root: Query<&ManagedWorktreeRoot>,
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
                OperationBundle::named("agent.checkout.create"),
                OperationRetained,
                OperationTarget::new(input.tab),
                OperationTargetRevision(revision),
            ))
            .id();
        creates.write(CreateCheckout {
            operation: checkout,
            directory: input.project.clone(),
            managed_root: root.iter().next().cloned().unwrap_or_default().0,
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
    root: Query<&ManagedWorktreeRoot>,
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
                OperationBundle::named("agent.checkout.branch"),
                OperationRetained,
                OperationTarget::new(input.tab),
                OperationTargetRevision(revision),
            ))
            .id();
        creates.write(CreateBranchCheckout {
            operation: checkout,
            directory: input.project.clone(),
            managed_root: root.iter().next().cloned().unwrap_or_default().0,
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

fn accept_prepared(
    mut prepared: PopulatedMessageReader<CheckoutPrepared>,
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

fn start_rebind(
    resolved: Query<&PreparedCheckout>,
    requests: Populated<
        (Entity, &WaitingCheckout),
        (
            With<ReadyActivation>,
            Without<WorkspaceFailure>,
            Without<WaitingRebind>,
            Without<AppliedCheckout>,
        ),
    >,
    sessions: Query<(&SessionId, &Cwd), With<Session>>,
    ancestors: Query<(Option<&ChildOf>, Option<&EntityTarget<Session>>)>,
    mut service: MessageWriter<ServiceRequest>,
    mut holds: MessageWriter<HoldCheckout>,
    connections: Query<(Entity, Ref<ServiceConnected>)>,
    mut commands: Commands,
) {
    for (operation, waiting) in &requests {
        let Ok(checkout) = resolved.get(waiting.checkout) else {
            commands.entity(operation).remove::<ReadyActivation>();
            continue;
        };
        let mut current = waiting.agent;
        let session = loop {
            let Ok((parent, target)) = ancestors.get(current) else {
                break None;
            };
            if let Some(target) = target {
                break Some(EntityTargetOps(*target).entity());
            }
            let Some(parent) = parent else {
                break None;
            };
            current = parent.parent();
        };
        let Some(session) = session else {
            continue;
        };
        let Ok((sid, cwd)) = sessions.get(session) else {
            continue;
        };
        let directory = checkout.activation.execution_dir.clone();
        let request_id = AgentRequestId::new();
        holds.write(HoldCheckout {
            operation: waiting.checkout,
            owner: operation,
        });
        service.write(ServiceRequest(ClientMessage::RebindAcpWorkspaceWithReply {
            request_id,
            sid: sid.0.clone(),
            cwd: directory.to_string_lossy().into_owned(),
        }));
        commands
            .entity(operation)
            .remove::<ReadyActivation>()
            .insert(WaitingRebind {
                request_id,
                session,
                sid: sid.0.clone(),
                directory,
                previous: cwd.0.clone(),
                returns: 0,
                checkout_root: Some(PathBuf::from(&checkout.activation.metadata.checkout_dir)),
                connection: connections
                    .single()
                    .ok()
                    .map(|(entity, connected)| (entity, connected.last_changed().get())),
            });
    }
}

fn activate_direct(
    resolved: Query<&PreparedCheckout>,
    requests: Populated<
        (Entity, &WaitingCheckout),
        (
            With<ReadyActivation>,
            Without<WorkspaceFailure>,
            Without<WaitingRebind>,
            Without<AppliedCheckout>,
        ),
    >,
    mut tabs: Query<&mut Tab>,
    mut commands: Commands,
) {
    for (operation, waiting) in &requests {
        commands.entity(operation).remove::<ReadyActivation>();
        let Ok(checkout) = resolved.get(waiting.checkout) else {
            continue;
        };
        let Ok(mut tab) = tabs.get_mut(waiting.tab) else {
            commands
                .entity(operation)
                .insert(WorkspaceFailure("tab not found".into()));
            continue;
        };
        let activation = checkout.activation.clone();
        tab.startup_dir = Some(activation.execution_dir.to_string_lossy().into_owned());
        if GeneratedTabName::from(tab.name.as_str()).0
            && let Some(name) = waiting.project.file_name().and_then(|name| name.to_str())
            && !name.is_empty()
        {
            tab.name = name.to_string();
        }
        commands
            .entity(waiting.tab)
            .insert((
                TabWorkspace {
                    project_dir: waiting.project.to_string_lossy().into_owned(),
                },
                activation.metadata,
                activation.ready,
                TabDirDecided,
            ))
            .remove::<(
                PendingProject,
                RepositoryNeedsWorktree,
                TabWorktreeUnavailable,
            )>();
        commands.entity(operation).insert(AppliedCheckout);
    }
}

fn retire(
    requests: Populated<(
        Entity,
        &AgentRequestGate,
        &WaitingCheckout,
        Has<WaitingRebind>,
    )>,
    terms: Query<(Entity, &ProcessId, &ChildOf)>,
    ancestors: Query<(Option<&ChildOf>, Has<Tab>)>,
    revisions: Query<&CheckoutTargetRevision>,
    mut cancels: MessageWriter<CancelCheckout>,
    mut commands: Commands,
) {
    for (operation, gate, waiting, rebind) in &requests {
        let mut resolved = None;
        for (agent, process, parent) in &terms {
            if *process != gate.anchor {
                continue;
            }
            let mut current = parent.parent();
            resolved = loop {
                match ancestors.get(current) {
                    Ok((_, true)) => break Some((agent, current)),
                    Ok((Some(parent), false)) => current = parent.parent(),
                    _ => break None,
                }
            };
            break;
        }
        if resolved.is_some_and(|(agent, tab)| agent == waiting.agent && tab == waiting.tab)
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
    requests: Populated<&WaitingCheckout, Added<AppliedCheckout>>,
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
                .insert(WorkspaceOutcome(AgentCommandResult::Error(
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
                    .insert(WorkspaceOutcome(AgentCommandResult::Text(text)))
                    .remove::<WaitingCheckout>();
            }
            Some(OperationState::Canceled) => {
                commands
                    .entity(waiting.checkout)
                    .try_remove::<OperationRetained>();
                commands
                    .entity(operation)
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(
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
                    .insert(WorkspaceOutcome(AgentCommandResult::Error(
                        "worktree activation failed".into(),
                    )))
                    .remove::<WaitingCheckout>();
            }
            Some(OperationState::Pending | OperationState::Running) => {}
        }
    }
}
