use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, ClientMessage, ProcessId, ServiceMessage};
use vmux_contract::agent::AgentRequestGate;
use vmux_contract::layout::tab::{
    Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable,
};
use vmux_contract::session::Session;
use vmux_ecs::{Cwd, EntityTarget, EntityTargetOps};
use vmux_git::worktree::{
    CheckoutTargetRevision, GeneratedTabName, PreparedCheckout, ReleaseCheckout, TabWorktreeReady,
};
use vmux_transport::{ServiceConnected, ServiceInbound, ServiceRequest};

use super::super::workspace::{PendingProject, RepositoryNeedsWorktree};
use super::{
    ActivationSyncSet, AppliedCheckout, ObservedRebind, PendingDirectory, ReturnRebind,
    ReturningRebind, WaitingCheckout, WaitingRebind, WorkspaceFailure, WorkspaceOutcome,
};
use directory::DirectoryActivationPlugin;
use rollback::RebindRollbackPlugin;

mod directory;
mod rollback;

pub(super) struct WorkspaceActivationPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ActivationPhase {
    Directory,
    Observe,
    Commit,
    Rollback,
}

impl Plugin for WorkspaceActivationPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                ActivationPhase::Directory,
                ActivationPhase::Observe,
                ActivationPhase::Commit,
                ActivationPhase::Rollback,
            )
                .chain()
                .in_set(ActivationSyncSet),
        )
        .add_plugins((DirectoryActivationPlugin, RebindRollbackPlugin))
        .add_systems(
            Update,
            (receive_rebind, retry_rebind, fail_observed_rebind)
                .chain()
                .in_set(ActivationPhase::Observe),
        )
        .add_systems(
            Update,
            (validate_rebind, commit_rebind)
                .chain()
                .in_set(ActivationPhase::Commit),
        );
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ValidatedRebind;

fn receive_rebind(
    mut completed: PopulatedMessageReader<ServiceInbound>,
    requests: Query<(Entity, &WaitingRebind)>,
    mut commands: Commands,
) {
    for completed in completed.read() {
        let ServiceMessage::AcpWorkspaceRebindResult {
            request_id,
            sid,
            cwd,
            error,
        } = &completed.0
        else {
            continue;
        };
        for (operation, waiting) in &requests {
            if waiting.request_id != *request_id || waiting.sid != *sid {
                continue;
            }
            commands.entity(operation).insert(ObservedRebind {
                directory: PathBuf::from(cwd),
                error: error.clone(),
            });
        }
    }
}

fn retry_rebind(
    connections: Query<(Entity, Ref<ServiceConnected>)>,
    mut requests: Query<&mut WaitingRebind, (Without<ObservedRebind>, Without<ReturnRebind>)>,
    mut service: MessageWriter<ServiceRequest>,
) {
    let Ok((entity, connected)) = connections.single() else {
        return;
    };
    let connection = Some((entity, connected.last_changed().get()));
    for mut waiting in &mut requests {
        if waiting.connection == connection {
            continue;
        }
        service.write(ServiceRequest(ClientMessage::RebindAcpWorkspaceWithReply {
            request_id: waiting.request_id,
            sid: waiting.sid.clone(),
            cwd: waiting.directory.to_string_lossy().into_owned(),
        }));
        waiting.connection = connection;
    }
}

fn fail_observed_rebind(
    requests: Populated<
        (Entity, &ObservedRebind, Option<&WaitingCheckout>),
        (With<WaitingRebind>, Without<ReturningRebind>),
    >,
    mut releases: MessageWriter<ReleaseCheckout>,
    mut commands: Commands,
) {
    for (operation, observed, checkout) in &requests {
        let Some(error) = &observed.error else {
            continue;
        };
        if let Some(checkout) = checkout {
            releases.write(ReleaseCheckout {
                operation: checkout.checkout,
                owner: operation,
            });
        }
        commands
            .entity(operation)
            .insert(WorkspaceFailure(error.clone()))
            .remove::<(WaitingRebind, ObservedRebind)>();
    }
}

fn validate_rebind(
    requests: Query<
        (
            Entity,
            &AgentRequestGate,
            &WaitingRebind,
            &ObservedRebind,
            Option<&WaitingCheckout>,
            Option<&PendingDirectory>,
            Has<WorkspaceFailure>,
        ),
        Without<ReturningRebind>,
    >,
    revisions: Query<&CheckoutTargetRevision>,
    tabs: Query<&Tab>,
    terms: Query<(Entity, &ProcessId, &ChildOf)>,
    ancestors: Query<(Option<&ChildOf>, Has<Tab>)>,
    mut commands: Commands,
) {
    for (operation, gate, waiting, observed, checkout, directory, failed) in &requests {
        if observed.error.is_some() {
            continue;
        }
        commands
            .entity(operation)
            .insert(Cwd(observed.directory.clone()));
        let mut actor = None;
        for (agent, process, parent) in &terms {
            if *process != gate.anchor {
                continue;
            }
            let mut current = parent.parent();
            actor = loop {
                match ancestors.get(current) {
                    Ok((_, true)) => break Some((agent, current)),
                    Ok((Some(parent), false)) => current = parent.parent(),
                    _ => break None,
                }
            };
            break;
        }
        let current = match (checkout, directory) {
            (Some(checkout), _) => {
                actor.is_some_and(|(agent, tab)| agent == checkout.agent && tab == checkout.tab)
                    && revisions
                        .get(checkout.tab)
                        .is_ok_and(|revision| revision.0 == checkout.revision)
            }
            (_, Some(directory)) => {
                actor.is_some_and(|(agent, tab)| agent == directory.agent && tab == directory.tab)
                    && tabs
                        .get(directory.tab)
                        .is_ok_and(|tab| tab.startup_dir == directory.previous_startup)
            }
            _ => false,
        };
        if failed || !current || observed.directory != waiting.directory {
            let reason = "workspace owner or native directory changed before activation";
            commands
                .entity(operation)
                .insert((ReturnRebind, WorkspaceFailure(reason.into())))
                .remove::<ObservedRebind>();
            continue;
        }
        commands.entity(operation).insert(ValidatedRebind);
    }
}

fn commit_rebind(
    requests: Query<
        (Entity, Option<&WaitingCheckout>, Option<&PendingDirectory>),
        (With<ValidatedRebind>, Without<ReturningRebind>),
    >,
    resolved: Query<&PreparedCheckout>,
    mut tabs: Query<&mut Tab>,
    mut sessions: Query<&mut Cwd, With<Session>>,
    ancestors: Query<(Option<&ChildOf>, Option<&EntityTarget<Session>>)>,
    mut releases: MessageWriter<ReleaseCheckout>,
    mut commands: Commands,
) {
    for (operation, checkout, directory) in &requests {
        let bound = match (checkout, directory) {
            (Some(c), _) => resolved
                .get(c.checkout)
                .map_err(|_| "prepared checkout is unavailable after rebind".to_string())
                .map(|p| {
                    (
                        c.tab,
                        c.agent,
                        &c.project,
                        p.activation.execution_dir.clone(),
                        Some(p.activation.clone()),
                    )
                }),
            (_, Some(d)) => Ok((d.tab, d.agent, &d.project, d.directory.clone(), None)),
            _ => Err("workspace activation is unavailable after rebind".into()),
        };
        let applied = bound.and_then(|(tab_entity, agent, project, exec, activation)| {
            let mut tab = tabs
                .get_mut(tab_entity)
                .map_err(|_| "tab not found".to_string())?;
            if let Some(dir) = directory
                && activation.is_none()
                && tab.startup_dir != dir.previous_startup
            {
                return Err("workspace owner or native directory changed before activation".into());
            }
            tab.startup_dir = Some(exec.to_string_lossy().into_owned());
            if GeneratedTabName::from(tab.name.as_str()).0
                && let Some(name) = project.file_name().and_then(|n| n.to_str())
                && !name.is_empty()
            {
                tab.name = name.to_string();
            }
            let ws = TabWorkspace {
                project_dir: project.to_string_lossy().into_owned(),
            };
            if let Some(act) = activation {
                commands
                    .entity(tab_entity)
                    .insert((ws, act.metadata, act.ready, TabDirDecided))
                    .remove::<(
                        PendingProject,
                        RepositoryNeedsWorktree,
                        TabWorktreeUnavailable,
                    )>();
            } else {
                commands
                    .entity(tab_entity)
                    .insert((ws, TabDirDecided))
                    .remove::<(
                        PendingProject,
                        RepositoryNeedsWorktree,
                        TabWorktree,
                        TabWorktreeReady,
                        TabWorktreeUnavailable,
                    )>();
            }
            Ok((agent, exec))
        });
        match applied {
            Ok((mut current, exec)) => {
                while let Ok((parent, target)) = ancestors.get(current) {
                    if let Some(target) = target {
                        if let Ok(mut cwd) = sessions.get_mut(EntityTargetOps(*target).entity()) {
                            cwd.0 = exec;
                        }
                        break;
                    }
                    let Some(parent) = parent else { break };
                    current = parent.parent();
                }
                let mut entity = commands.entity(operation);
                if let Some(checkout) = checkout {
                    releases.write(ReleaseCheckout {
                        operation: checkout.checkout,
                        owner: operation,
                    });
                    entity.insert(AppliedCheckout);
                } else if let Some(directory) = directory {
                    let message = format!(
                        "Worktree ready: {}\nContinue the original request immediately in this directory. Do not stop after setup or search for optional tools.",
                        directory.directory.display()
                    );
                    entity
                        .insert(WorkspaceOutcome(AgentCommandResult::Text(message)))
                        .remove::<PendingDirectory>();
                }
                entity.remove::<(WaitingRebind, ObservedRebind, ValidatedRebind)>();
            }
            Err(error) => {
                commands
                    .entity(operation)
                    .insert((ReturnRebind, WorkspaceFailure(error)))
                    .remove::<(ObservedRebind, ValidatedRebind)>();
            }
        }
    }
}
