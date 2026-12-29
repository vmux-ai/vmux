use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId, ClientMessage, ProcessId};
use vmux_contract::agent::AgentRequestGate;
use vmux_contract::layout::tab::{
    Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable,
};
use vmux_contract::session::{Session, SessionId};
use vmux_ecs::{Cwd, EntityTarget, EntityTargetOps};
use vmux_git::worktree::{GeneratedTabName, TabWorktreeReady};
use vmux_transport::{ServiceConnected, ServiceRequest};

use super::super::super::workspace::{PendingProject, RepositoryNeedsWorktree};
use super::super::{
    DirectoryFinishSet, PendingDirectory, WaitingRebind, WorkspaceFailure, WorkspaceOutcome,
};
use super::ActivationPhase;

pub(super) struct DirectoryActivationPlugin;

impl Plugin for DirectoryActivationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (begin, ApplyDeferred, apply_direct)
                .chain()
                .in_set(ActivationPhase::Directory),
        )
        .add_systems(Update, finish.in_set(DirectoryFinishSet));
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct DirectDirectory;

fn begin(
    requests: Query<
        (Entity, &AgentRequestGate, &PendingDirectory),
        (
            Without<WaitingRebind>,
            Without<DirectDirectory>,
            Without<WorkspaceOutcome>,
            Without<WorkspaceFailure>,
        ),
    >,
    terms: Query<(Entity, &ProcessId, &ChildOf)>,
    ancestors: Query<(Option<&ChildOf>, Has<Tab>, Option<&EntityTarget<Session>>)>,
    tabs: Query<&Tab>,
    sessions: Query<(&SessionId, &Cwd), With<Session>>,
    mut service: MessageWriter<ServiceRequest>,
    connections: Query<(Entity, Ref<ServiceConnected>)>,
    mut commands: Commands,
) {
    for (operation, gate, intent) in &requests {
        let mut resolved = None;
        for (agent, process, parent) in &terms {
            if *process != gate.anchor {
                continue;
            }
            let mut current = parent.parent();
            resolved = loop {
                match ancestors.get(current) {
                    Ok((_, true, _)) => break Some((agent, current)),
                    Ok((Some(parent), false, _)) => current = parent.parent(),
                    _ => break None,
                }
            };
            break;
        }
        if !resolved.is_some_and(|(agent, tab)| agent == intent.agent && tab == intent.tab)
            || !tabs
                .get(intent.tab)
                .is_ok_and(|tab| tab.startup_dir == intent.previous_startup)
        {
            commands.entity(operation).insert(WorkspaceFailure(
                "workspace owner changed before activation".into(),
            ));
            continue;
        }
        let mut current = intent.agent;
        let session = loop {
            let Ok((parent, _, target)) = ancestors.get(current) else {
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
        if let Some(session) = session
            && let Ok((sid, cwd)) = sessions.get(session)
        {
            let request_id = AgentRequestId::new();
            service.write(ServiceRequest(ClientMessage::RebindAcpWorkspaceWithReply {
                request_id,
                sid: sid.0.clone(),
                cwd: intent.directory.to_string_lossy().into_owned(),
            }));
            commands.entity(operation).insert(WaitingRebind {
                request_id,
                session,
                sid: sid.0.clone(),
                directory: intent.directory.clone(),
                previous: cwd.0.clone(),
                returns: 0,
                checkout_root: None,
                connection: connections
                    .single()
                    .ok()
                    .map(|(entity, connected)| (entity, connected.last_changed().get())),
            });
            continue;
        }
        commands.entity(operation).insert(DirectDirectory);
    }
}

fn apply_direct(
    requests: Populated<(Entity, &PendingDirectory), With<DirectDirectory>>,
    mut tabs: Query<&mut Tab>,
    mut commands: Commands,
) {
    for (operation, intent) in &requests {
        let result = match tabs.get_mut(intent.tab) {
            Ok(mut tab) => {
                tab.startup_dir = Some(intent.directory.to_string_lossy().into_owned());
                if GeneratedTabName::from(tab.name.as_str()).0
                    && let Some(name) = intent.project.file_name().and_then(|name| name.to_str())
                    && !name.is_empty()
                {
                    tab.name = name.to_string();
                }
                commands
                    .entity(intent.tab)
                    .insert((
                        TabWorkspace {
                            project_dir: intent.project.to_string_lossy().into_owned(),
                        },
                        TabDirDecided,
                    ))
                    .remove::<(
                        PendingProject,
                        RepositoryNeedsWorktree,
                        TabWorktree,
                        TabWorktreeReady,
                        TabWorktreeUnavailable,
                    )>();
                AgentCommandResult::Text(format!(
                    "Worktree ready: {}\nContinue the original request immediately in this directory. Do not stop after setup or search for optional tools.",
                    intent.directory.display()
                ))
            }
            Err(_) => AgentCommandResult::Error("tab not found".into()),
        };
        commands
            .entity(operation)
            .insert(WorkspaceOutcome(result))
            .remove::<(PendingDirectory, DirectDirectory)>();
    }
}

fn finish(
    requests: Query<(Entity, &WorkspaceFailure), (With<PendingDirectory>, Without<WaitingRebind>)>,
    mut commands: Commands,
) {
    for (operation, error) in &requests {
        commands
            .entity(operation)
            .insert(WorkspaceOutcome(AgentCommandResult::Error(error.0.clone())))
            .remove::<PendingDirectory>();
    }
}
