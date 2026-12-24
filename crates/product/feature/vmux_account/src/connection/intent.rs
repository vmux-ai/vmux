use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::record::Scope;
use vmux_ecs::{EntityTarget, Operation, Ready, Revision};

#[cfg(any(feature = "cloud", all(test, feature = "local")))]
use super::OpenRequest;
use super::{
    CancelConnectRequest, CloudAvailable, ConnectRequest, Connection, ConnectionError,
    DisconnectRequest, Disconnecting, Flow, PendingBinding, Phase, RemoteAccount, Server,
};
use crate::catalog::Catalog;
use crate::{Account, Binding, Failure, LinkRequest, Location, MutationCompleted, Root, Set};

pub(super) struct IntentPlugin;

impl bevy_app::Plugin for IntentPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                cancel.run_if(on_message::<CancelConnectRequest>),
                disconnect.run_if(on_message::<DisconnectRequest>),
                connect.run_if(on_message::<ConnectRequest>),
            )
                .chain()
                .in_set(Flow::Intent),
        )
        .add_systems(
            Update,
            complete
                .after(Set::Reply)
                .before(Set::Publish)
                .run_if(on_message::<MutationCompleted>)
                .run_if(
                    any_with_component::<PendingBinding>
                        .or_else(any_with_component::<PendingDisconnect>),
                ),
        );
    }
}

#[derive(Component)]
struct PendingDisconnect(Uuid);

fn cancel(
    mut requests: MessageReader<CancelConnectRequest>,
    catalog: Catalog,
    connections: Cancelable,
    mut commands: Commands,
) {
    for request in requests.read() {
        if catalog
            .account(request.root)
            .is_none_or(|(_, id)| id != request.account_id)
        {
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
    mut requests: MessageReader<ConnectRequest>,
    catalog: Catalog,
    roots: Configured,
    account_state: Query<(&Revision, Option<&Binding>), With<Account>>,
    connections: Query<(Entity, &ChildOf), With<Connection>>,
    #[cfg(any(feature = "cloud", all(test, feature = "local")))] mut opens: MessageWriter<
        OpenRequest,
    >,
    mut commands: Commands,
) {
    let mut started = std::collections::HashSet::new();
    for request in requests.read() {
        let Some((account, id)) = catalog.account(request.root) else {
            continue;
        };
        if id != request.account_id || !started.insert(request.root) {
            continue;
        }
        let Ok((server, location)) = roots.get(request.root) else {
            commands
                .entity(request.root)
                .insert(ConnectionError(Failure::access_denied()));
            continue;
        };
        for (entity, owner) in &connections {
            if owner.parent() == request.root {
                commands.entity(entity).despawn();
            }
        }
        let Ok((revision, binding)) = account_state.get(account) else {
            continue;
        };
        let generation = match binding {
            Some(binding) if crate::BindingState::from(binding).linked => {
                binding.credential_generation
            }
            _ => revision.0,
        };
        let entity = commands
            .spawn((
                Operation::bundle("account.connect").unwrap(),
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
    mut requests: MessageReader<DisconnectRequest>,
    catalog: Catalog,
    connections: Query<(Entity, &ChildOf), With<Connection>>,
    mut links: MessageWriter<LinkRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if catalog
            .account(request.root)
            .is_none_or(|(_, id)| id != request.account_id)
        {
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
    mut results: MessageReader<MutationCompleted>,
    connections: BindingReplies,
    disconnects: Query<(Entity, &PendingDisconnect), With<Root>>,
    catalog: Catalog,
    bindings: Query<&Binding, With<Account>>,
    mut commands: Commands,
) {
    for result in results.read() {
        for (entity, owner, pending, server, generation, remote) in &connections {
            if owner.parent() != result.root || pending.0 != result.operation_id {
                continue;
            }
            match &result.result {
                Ok(_) => {
                    let bound = catalog.account(result.root).is_some_and(|(account, _)| {
                        bindings.get(account).is_ok_and(|binding| {
                            binding.server == server.to_string()
                                && binding.credential_generation == generation.0
                                && binding.account_id.as_deref()
                                    == Some(remote.0.to_string().as_str())
                        })
                    });
                    if !bound {
                        commands
                            .entity(result.root)
                            .insert(ConnectionError(Failure::account_mismatch()));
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

type Cancelable<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static ChildOf, &'static vmux_ecs::Uuid),
    (With<Connection>, Without<PendingBinding>),
>;

type Configured<'w, 's> = Query<
    'w,
    's,
    (&'static Server, &'static Location),
    (
        With<Root>,
        With<Ready>,
        With<CloudAvailable>,
        Without<Disconnecting>,
    ),
>;

type BindingReplies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static PendingBinding,
        &'static Server,
        &'static Revision,
        &'static RemoteAccount,
    ),
    With<Connection>,
>;
