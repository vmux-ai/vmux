use std::collections::HashSet;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::record::Scope;
use vmux_ecs::{EntityTarget, OperationBundle, Ready, Revision};

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
use super::OpenRequest;
use super::{
    CancelConnectRequest, CloudAvailable, ConnectRequest, Connection, ConnectionError,
    DisconnectRequest, Disconnecting, Flow, PendingBinding, Phase, RemoteAccount, Server,
};
#[cfg(feature = "cloud")]
use crate::cloud::transport::NativePeer;
use crate::{
    Account, Binding, Failure, FailureKind, LinkRequest, Location, MutationCompleted, Root, Set,
};

pub(super) struct IntentPlugin;

impl bevy_app::Plugin for IntentPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (cancel, disconnect, connect).chain().in_set(Flow::Intent),
        )
        .add_systems(
            Update,
            complete.after(Set::Reply).before(Set::Publish).run_if(
                any_with_component::<PendingBinding>
                    .or_else(any_with_component::<PendingDisconnect>),
            ),
        );
    }
}

#[derive(Component)]
struct PendingDisconnect(Uuid);

fn cancel(
    mut requests: PopulatedMessageReader<CancelConnectRequest>,
    accounts: Query<(&vmux_ecs::Uuid, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    connections: Query<
        (Entity, &ChildOf, &vmux_ecs::Uuid),
        (With<Connection>, Without<PendingBinding>),
    >,
    mut commands: Commands,
) {
    for request in requests.read() {
        let matched = accounts.iter().any(|(id, parent)| {
            parent.is_some_and(|p| p.parent() == request.root)
                && id.0.parse::<Uuid>().ok() == Some(request.account_id)
        });
        if !matched {
            continue;
        }
        for (entity, owner, id) in &connections {
            if owner.parent() == request.root && id.0 == request.connection_id.to_string() {
                commands.entity(entity).despawn();
            }
        }
    }
}

fn connect(
    mut requests: PopulatedMessageReader<ConnectRequest>,
    accounts: Query<
        (
            Entity,
            &vmux_ecs::Uuid,
            &Revision,
            Option<&Binding>,
            Option<&ChildOf>,
        ),
        (With<Account>, Without<Root>),
    >,
    roots: Query<
        (&Server, &Location),
        (
            With<Root>,
            With<Ready>,
            With<CloudAvailable>,
            Without<Disconnecting>,
        ),
    >,
    connections: Query<(Entity, &ChildOf), With<Connection>>,
    #[cfg(any(feature = "cloud", all(test, feature = "local")))] mut opens: MessageWriter<
        OpenRequest,
    >,
    mut commands: Commands,
) {
    let mut started = HashSet::new();
    for request in requests.read() {
        let Some((account, id, revision, binding)) = accounts
            .iter()
            .find(|(_, _, _, _, parent)| parent.is_some_and(|p| p.parent() == request.root))
            .and_then(|(entity, id, rev, binding, _)| {
                Some((entity, id.0.parse::<Uuid>().ok()?, rev, binding))
            })
        else {
            continue;
        };
        if id != request.account_id || !started.insert(request.root) {
            continue;
        }
        let Ok((server, location)) = roots.get(request.root) else {
            commands
                .entity(request.root)
                .insert(ConnectionError(Failure::from(FailureKind::AccessDenied)));
            continue;
        };
        for (entity, owner) in &connections {
            if owner.parent() == request.root {
                commands.entity(entity).despawn();
            }
        }
        let generation = match binding {
            Some(binding) if crate::BindingState::from(binding).linked => {
                binding.credential_generation
            }
            _ => revision.0,
        };
        let entity = commands
            .spawn((
                OperationBundle::named("account.connect"),
                Connection,
                Phase::Connecting,
                Scope(id),
                Revision(generation),
                EntityTarget::<Account>::new(account),
                ChildOf(request.root),
                server.clone(),
                Location(location.0.clone()),
            ))
            .id();
        #[cfg(feature = "cloud")]
        commands.entity(entity).insert(NativePeer);
        commands.entity(request.root).remove::<ConnectionError>();
        #[cfg(any(feature = "cloud", all(test, feature = "local")))]
        opens.write(OpenRequest {
            entity,
            server: server.clone(),
        });
        #[cfg(not(any(feature = "cloud", all(test, feature = "local"))))]
        let _ = entity;
    }
}

fn disconnect(
    mut requests: PopulatedMessageReader<DisconnectRequest>,
    accounts: Query<(&vmux_ecs::Uuid, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    connections: Query<(Entity, &ChildOf), With<Connection>>,
    mut links: MessageWriter<LinkRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let matched = accounts.iter().any(|(id, parent)| {
            parent.is_some_and(|p| p.parent() == request.root)
                && id.0.parse::<Uuid>().ok() == Some(request.account_id)
        });
        if !matched {
            continue;
        }
        for (entity, owner) in &connections {
            if owner.parent() == request.root {
                commands.entity(entity).despawn();
            }
        }
        let operation_id = Uuid::new_v4();
        commands
            .entity(request.root)
            .insert((PendingDisconnect(operation_id), Disconnecting))
            .remove::<ConnectionError>();
        links.write(LinkRequest {
            root: request.root,
            operation_id,
            account_id: request.account_id,
            binding: Binding::default(),
        });
    }
}

fn complete(
    mut results: PopulatedMessageReader<MutationCompleted>,
    connections: Query<
        (
            Entity,
            &ChildOf,
            &PendingBinding,
            &Server,
            &Revision,
            &RemoteAccount,
        ),
        With<Connection>,
    >,
    disconnects: Query<(Entity, &PendingDisconnect), With<Root>>,
    accounts: Query<(&vmux_ecs::Uuid, &Binding, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    mut commands: Commands,
) {
    for result in results.read() {
        for (entity, owner, pending, server, generation, remote) in &connections {
            if owner.parent() != result.root || pending.0 != result.operation_id {
                continue;
            }
            match &result.result {
                Ok(_) => {
                    let bound = accounts.iter().any(|(id, binding, parent)| {
                        parent.is_some_and(|p| p.parent() == result.root)
                            && id.0.parse::<Uuid>().is_ok()
                            && binding.server == server.to_string()
                            && binding.credential_generation == generation.0
                            && binding.account_id.as_deref() == Some(remote.0.to_string().as_str())
                    });
                    if !bound {
                        commands
                            .entity(result.root)
                            .insert(ConnectionError(Failure::from(FailureKind::AccountMismatch)));
                        commands.entity(entity).despawn();
                        continue;
                    }
                    commands
                        .entity(entity)
                        .insert(Phase::Connected)
                        .remove::<PendingBinding>();
                }
                Err(error) => {
                    commands
                        .entity(result.root)
                        .insert(ConnectionError(error.clone()));
                    commands.entity(entity).despawn();
                }
            }
        }
        for (root, pending) in &disconnects {
            if root != result.root || pending.0 != result.operation_id {
                continue;
            }
            commands
                .entity(root)
                .remove::<PendingDisconnect>()
                .remove::<Disconnecting>();
            if let Err(error) = &result.result {
                commands.entity(root).insert(ConnectionError(error.clone()));
            }
        }
    }
}
