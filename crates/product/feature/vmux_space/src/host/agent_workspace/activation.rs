use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId, ClientMessage, ServiceMessage};
use vmux_ecs::Cwd;
use vmux_ecs::agent::AgentRequestGate;
use vmux_ecs::service::{ServiceConnected, ServiceInbound, ServiceRequest};
use vmux_layout::tab::Tab;
use vmux_layout::worktree::{
    CheckoutTargetRevision, PreparedCheckout, ReleaseCheckout, RetainCheckout,
};
use vmux_session::Session;

use super::super::workspace::AgentWorkspaceState;
use super::{
    ActivationSyncSet, Actors, AppliedCheckout, DirectoryFinishSet, ObservedRebind,
    PendingDirectory, ReturnRebind, ReturningRebind, WaitingCheckout, WaitingRebind,
    WorkspaceFailure, WorkspaceResult,
};

pub(super) struct WorkspaceActivationPlugin;

impl Plugin for WorkspaceActivationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                begin_directory,
                receive_rebind,
                retry_rebind,
                fail_observed_rebind,
                validate_rebind,
                commit_rebind,
                begin_return,
                complete_return,
            )
                .chain()
                .in_set(ActivationSyncSet),
        )
        .add_systems(Update, finish_directory.in_set(DirectoryFinishSet));
    }
}

fn begin_directory(
    requests: Query<
        (Entity, &AgentRequestGate, &PendingDirectory),
        (
            Without<WaitingRebind>,
            Without<WorkspaceResult>,
            Without<WorkspaceFailure>,
        ),
    >,
    actors: Actors,
    mut workspace: AgentWorkspaceState,
    mut service: MessageWriter<ServiceRequest>,
    connections: Query<(Entity, Ref<ServiceConnected>)>,
    mut commands: Commands,
) {
    for (operation, gate, intent) in &requests {
        if !actors
            .resolve(gate.anchor)
            .is_ok_and(|(agent, tab)| agent == intent.agent && tab == intent.tab)
            || !workspace
                .tabs
                .get(intent.tab)
                .is_ok_and(|tab| tab.startup_dir == intent.previous_startup)
        {
            commands.entity(operation).insert(WorkspaceFailure(
                "workspace owner changed before activation".into(),
            ));
            continue;
        }
        if let Some((session, sid, previous)) = workspace.session(intent.agent) {
            let request_id = AgentRequestId::new();
            service.write(ServiceRequest(ClientMessage::RebindAcpWorkspaceWithReply {
                request_id,
                sid: sid.clone(),
                cwd: intent.directory.to_string_lossy().into_owned(),
            }));
            commands.entity(operation).insert(WaitingRebind {
                request_id,
                session,
                sid,
                directory: intent.directory.clone(),
                previous,
                returns: 0,
                checkout_root: None,
                connection: connections
                    .single()
                    .ok()
                    .map(|(entity, connected)| (entity, connected.last_changed().get())),
            });
            continue;
        }
        let result = match workspace.activate_directory(
            intent.tab,
            intent.agent,
            &intent.project,
            &intent.directory,
            &mut commands,
        ) {
            Ok(_) => AgentCommandResult::Text(format!(
                "Worktree ready: {}\nContinue the original request immediately in this directory. Do not stop after setup or search for optional tools.",
                intent.directory.display()
            )),
            Err(error) => AgentCommandResult::Error(error),
        };
        commands
            .entity(operation)
            .insert(WorkspaceResult(result))
            .remove::<PendingDirectory>();
    }
}

fn receive_rebind(
    mut completed: MessageReader<ServiceInbound>,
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

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ValidatedRebind;

type FailedRebindRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ObservedRebind,
        Option<&'static WaitingCheckout>,
    ),
    (With<WaitingRebind>, Without<ReturningRebind>),
>;

type RebindRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static AgentRequestGate,
        &'static WaitingRebind,
        &'static ObservedRebind,
        Option<&'static WaitingCheckout>,
        Option<&'static PendingDirectory>,
        Has<WorkspaceFailure>,
    ),
    Without<ReturningRebind>,
>;

type ValidatedRebindRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static WaitingCheckout>,
        Option<&'static PendingDirectory>,
    ),
    (With<ValidatedRebind>, Without<ReturningRebind>),
>;

fn fail_observed_rebind(
    requests: FailedRebindRequests,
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
    requests: RebindRequests,
    revisions: Query<&CheckoutTargetRevision>,
    tabs: Query<&Tab>,
    actors: Actors,
    mut commands: Commands,
) {
    for (operation, gate, waiting, observed, checkout, directory, failed) in &requests {
        if observed.error.is_some() {
            continue;
        }
        commands
            .entity(operation)
            .insert(Cwd(observed.directory.clone()));
        let actor = actors.resolve(gate.anchor);
        let current = match (checkout, directory) {
            (Some(checkout), _) => {
                actor.is_ok_and(|(agent, tab)| agent == checkout.agent && tab == checkout.tab)
                    && revisions
                        .get(checkout.tab)
                        .is_ok_and(|revision| revision.0 == checkout.revision)
            }
            (_, Some(directory)) => {
                actor.is_ok_and(|(agent, tab)| agent == directory.agent && tab == directory.tab)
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
    requests: ValidatedRebindRequests,
    resolved: Query<&PreparedCheckout>,
    mut workspace: AgentWorkspaceState,
    mut releases: MessageWriter<ReleaseCheckout>,
    mut commands: Commands,
) {
    for (operation, checkout, directory) in &requests {
        let result = match (checkout, directory) {
            (Some(checkout), _) => match resolved.get(checkout.checkout) {
                Ok(prepared) => workspace
                    .activate_worktree(
                        checkout.tab,
                        checkout.agent,
                        &checkout.project,
                        prepared.activation.clone(),
                        &mut commands,
                    )
                    .map(|_| ()),
                Err(_) => Err("prepared checkout is unavailable after rebind".into()),
            },
            (_, Some(directory)) => {
                if !workspace
                    .tabs
                    .get(directory.tab)
                    .is_ok_and(|tab| tab.startup_dir == directory.previous_startup)
                {
                    Err("workspace owner or native directory changed before activation".into())
                } else {
                    workspace
                        .activate_directory(
                            directory.tab,
                            directory.agent,
                            &directory.project,
                            &directory.directory,
                            &mut commands,
                        )
                        .map(|_| ())
                }
            }
            _ => Err("workspace activation is unavailable after rebind".into()),
        };
        match result {
            Ok(()) => {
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
                        .insert(WorkspaceResult(AgentCommandResult::Text(message)))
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

fn begin_return(
    mut requests: Query<(Entity, &mut WaitingRebind), With<ReturnRebind>>,
    workspace: AgentWorkspaceState,
    mut service: MessageWriter<ServiceRequest>,
    connections: Query<(Entity, Ref<ServiceConnected>)>,
    mut commands: Commands,
) {
    for (operation, mut waiting) in &mut requests {
        waiting.request_id = AgentRequestId::new();
        waiting.directory = workspace
            .session_directory(waiting.session, &waiting.sid)
            .unwrap_or_else(|| waiting.previous.clone());
        waiting.returns += 1;
        waiting.connection = connections
            .single()
            .ok()
            .map(|(entity, connected)| (entity, connected.last_changed().get()));
        service.write(ServiceRequest(ClientMessage::RebindAcpWorkspaceWithReply {
            request_id: waiting.request_id,
            sid: waiting.sid.clone(),
            cwd: waiting.directory.to_string_lossy().into_owned(),
        }));
        commands
            .entity(operation)
            .insert(ReturningRebind)
            .remove::<ReturnRebind>();
    }
}

fn complete_return(
    requests: Query<
        (
            Entity,
            &WaitingRebind,
            &ObservedRebind,
            &Cwd,
            Option<&WaitingCheckout>,
        ),
        (With<ReturningRebind>, Without<Session>),
    >,
    mut workspace: AgentWorkspaceState,
    mut retained: MessageWriter<RetainCheckout>,
    mut releases: MessageWriter<ReleaseCheckout>,
    mut commands: Commands,
) {
    for (operation, waiting, observed, known, checkout) in &requests {
        let actual = if observed.error.is_some() {
            &known.0
        } else {
            &observed.directory
        };
        let desired = workspace
            .session_directory(waiting.session, &waiting.sid)
            .unwrap_or_else(|| waiting.previous.clone());
        if observed.error.is_none() && actual != &desired && waiting.returns < 2 {
            commands
                .entity(operation)
                .insert((ReturnRebind, Cwd(actual.clone())))
                .remove::<(ObservedRebind, ReturningRebind)>();
            continue;
        }
        workspace.set_session_directory(waiting.session, &waiting.sid, actual);
        if let Some(checkout) = checkout
            && waiting
                .checkout_root
                .as_ref()
                .is_some_and(|root| actual.starts_with(root))
        {
            retained.write(RetainCheckout {
                operation: checkout.checkout,
                reason: "checkout retained because the native session still uses it after canceled activation".into(),
            });
        }
        if let Some(checkout) = checkout {
            releases.write(ReleaseCheckout {
                operation: checkout.checkout,
                owner: operation,
            });
        }
        if let Some(error) = &observed.error {
            commands.entity(operation).insert(WorkspaceFailure(format!(
                "native workspace rollback failed: {error}"
            )));
        }
        commands
            .entity(operation)
            .remove::<(WaitingRebind, ObservedRebind, ReturningRebind)>();
    }
}

fn finish_directory(
    requests: Query<(Entity, &WorkspaceFailure), (With<PendingDirectory>, Without<WaitingRebind>)>,
    mut commands: Commands,
) {
    for (operation, error) in &requests {
        commands
            .entity(operation)
            .insert(WorkspaceResult(AgentCommandResult::Error(error.0.clone())))
            .remove::<PendingDirectory>();
    }
}
