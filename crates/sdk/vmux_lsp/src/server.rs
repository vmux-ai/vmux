use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::Ordering;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, OperationBundle, OperationCompleted, OperationState, OperationTarget};

use crate::{Document, DocumentConnection, Root, Server, ServerKey, Set, Transport};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ServerPhase {
    Control,
    Launch,
    Monitor,
}

pub(crate) struct ServersPlugin;

impl Plugin for ServersPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<RestartServer>()
            .add_message::<StopServer>()
            .add_message::<LaunchServer>()
            .configure_sets(
                Update,
                (
                    ServerPhase::Control,
                    ServerPhase::Launch,
                    ServerPhase::Monitor,
                )
                    .chain()
                    .in_set(Set::Servers),
            )
            .add_systems(
                Update,
                (reset, restart, stop, cancel_start)
                    .chain()
                    .in_set(ServerPhase::Control),
            )
            .add_systems(Update, (accept, finish).chain().in_set(ServerPhase::Launch))
            .add_systems(Update, (poll, retire).chain().in_set(ServerPhase::Monitor));
    }
}

#[derive(Component)]
pub struct StartServer;

#[derive(Component)]
pub struct Stopped;

#[derive(Component)]
pub struct ServerFailure(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
struct LaunchTicket {
    operation: Entity,
    server: Entity,
    root: Entity,
    root_path: PathBuf,
    command: String,
    arguments: Vec<String>,
}

#[derive(Message, Clone)]
pub struct LaunchServer {
    pub operation: Entity,
    pub server: Entity,
    pub key: ServerKey,
    root: Entity,
}

#[derive(Component)]
pub struct ServerCompleted {
    operation: Entity,
    server: Entity,
    root: Entity,
    root_path: PathBuf,
    command: String,
    arguments: Vec<String>,
    result: Option<Result<Transport, String>>,
}

impl From<(LaunchServer, Result<Transport, String>)> for ServerCompleted {
    fn from((launch, result): (LaunchServer, Result<Transport, String>)) -> Self {
        Self {
            operation: launch.operation,
            server: launch.server,
            root: launch.root,
            root_path: launch.key.root,
            command: launch.key.command,
            arguments: launch.key.arguments,
            result: Some(result),
        }
    }
}

#[derive(Message)]
pub struct RestartServer {
    pub server: Entity,
}

#[derive(Message)]
pub struct StopServer {
    pub server: Entity,
}

#[derive(Component)]
struct Starting(Entity);

type RootChanges = (With<Root>, Changed<Cwd>);

fn reset(
    roots: Populated<(Entity, Ref<Cwd>), RootChanges>,
    servers: Query<(Entity, &ChildOf), With<Server>>,
    mut commands: Commands,
) {
    for (root, path) in &roots {
        if path.is_added() {
            continue;
        }
        for (server, parent) in &servers {
            if parent.parent() == root {
                commands.entity(server).despawn();
            }
        }
    }
}

fn restart(
    mut requests: PopulatedMessageReader<RestartServer>,
    servers: Query<(&ServerKey, &ChildOf), With<Server>>,
    roots: Query<&Cwd, With<Root>>,
    mut commands: Commands,
) {
    let mut consumed = HashSet::new();
    for request in requests.read() {
        if !consumed.insert(request.server) {
            continue;
        }
        let Ok((key, parent)) = servers.get(request.server) else {
            continue;
        };
        let root = parent.parent();
        let Ok(path) = roots.get(root) else { continue };
        if path.0 != key.root {
            continue;
        }
        commands.entity(request.server).despawn();
        commands.spawn((
            Server,
            key.clone(),
            StartServer,
            ChildOf(root),
            Name::new(key.command.clone()),
        ));
    }
}

fn stop(
    mut requests: PopulatedMessageReader<StopServer>,
    servers: Query<(), With<Server>>,
    documents: Query<(Entity, &ChildOf), With<Document>>,
    starts: Query<(Entity, &LaunchTicket, &OperationState)>,
    mut commands: Commands,
) {
    let mut consumed = HashSet::new();
    for request in requests.read() {
        if !consumed.insert(request.server) || !servers.contains(request.server) {
            continue;
        }
        for (document, parent) in &documents {
            if parent.parent() == request.server {
                commands.entity(document).try_despawn();
            }
        }
        for (operation, ticket, state) in &starts {
            if ticket.server == request.server
                && matches!(state, OperationState::Pending | OperationState::Running)
            {
                commands.entity(operation).insert(OperationState::Canceled);
            }
        }
        commands
            .entity(request.server)
            .remove::<(Transport, StartServer, Starting, ServerFailure)>()
            .insert(Stopped);
    }
}

fn accept(
    servers: Populated<
        (
            Entity,
            &ServerKey,
            &ChildOf,
            Option<&Transport>,
            Has<Starting>,
        ),
        (With<Server>, With<StartServer>),
    >,
    roots: Query<&Cwd, With<Root>>,
    mut launches: MessageWriter<LaunchServer>,
    mut commands: Commands,
) {
    for (server, key, parent, transport, starting) in &servers {
        commands.entity(server).remove::<StartServer>();
        if transport.is_some() || starting {
            continue;
        }
        let root = parent.parent();
        let valid = roots.get(root).is_ok_and(|path| path.0 == key.root);
        if !valid {
            commands
                .entity(server)
                .insert(ServerFailure("server root is unavailable".into()));
            continue;
        }
        commands.entity(server).remove::<(Stopped, ServerFailure)>();
        let operation = commands
            .spawn((
                OperationBundle::named("lsp.start"),
                OperationTarget::new(server),
                ChildOf(server),
            ))
            .id();
        commands.entity(server).insert(Starting(operation));
        let ticket = LaunchTicket {
            operation,
            server,
            root,
            root_path: key.root.clone(),
            command: key.command.clone(),
            arguments: key.arguments.clone(),
        };
        commands.entity(operation).insert(ticket);
        launches.write(LaunchServer {
            operation,
            server,
            key: key.clone(),
            root,
        });
    }
}

type StartingServers = (With<Server>, With<Starting>);

fn finish(
    mut completed: Populated<(Entity, &LaunchTicket, &mut ServerCompleted, &OperationState)>,
    servers: Query<(&ServerKey, &ChildOf, &Starting), StartingServers>,
    roots: Query<&Cwd, With<Root>>,
    mut commands: Commands,
) {
    for (operation, accepted, mut completed, state) in &mut completed {
        let Some(result) = completed.result.take() else {
            continue;
        };
        let matches_ticket = completed.operation == accepted.operation
            && completed.server == accepted.server
            && completed.root == accepted.root
            && completed.root_path == accepted.root_path
            && completed.command == accepted.command
            && completed.arguments == accepted.arguments;
        if !matches_ticket {
            commands.entity(operation).remove::<ServerCompleted>();
            continue;
        }
        let current = accepted.operation == operation
            && servers
                .get(accepted.server)
                .is_ok_and(|(key, parent, starting)| {
                    key.root == accepted.root_path
                        && key.command == accepted.command
                        && key.arguments == accepted.arguments
                        && parent.parent() == accepted.root
                        && starting.0 == operation
                })
            && roots
                .get(accepted.root)
                .is_ok_and(|path| path.0 == accepted.root_path);
        if !current || !matches!(state, OperationState::Pending | OperationState::Running) {
            if matches!(state, OperationState::Pending | OperationState::Running) {
                commands.entity(operation).insert(OperationState::Canceled);
            }
            commands.entity(operation).remove::<ServerCompleted>();
            continue;
        }
        commands.entity(accepted.server).remove::<Starting>();
        match result {
            Ok(transport) => {
                commands.entity(accepted.server).insert(transport);
                commands.trigger(OperationCompleted {
                    entity: operation,
                    result: Ok(()),
                });
            }
            Err(error) => {
                commands
                    .entity(accepted.server)
                    .insert(ServerFailure(error.clone()));
                commands.trigger(OperationCompleted {
                    entity: operation,
                    result: Err(error),
                });
            }
        }
        commands.entity(operation).remove::<ServerCompleted>();
    }
}

fn cancel_start(
    servers: Populated<(Entity, &Starting), With<Server>>,
    operations: Query<&OperationState>,
    mut commands: Commands,
) {
    for (server, starting) in &servers {
        if operations
            .get(starting.0)
            .is_ok_and(|state| matches!(state, OperationState::Pending | OperationState::Running))
        {
            continue;
        }
        commands.entity(server).remove::<Starting>();
    }
}

fn poll(
    transports: Populated<(Entity, &Transport), With<Server>>,
    documents: Query<(Entity, &ChildOf), With<Document>>,
    mut commands: Commands,
) {
    for (server, transport) in &transports {
        if !transport.exited.load(Ordering::Acquire) {
            continue;
        }
        for (document, parent) in &documents {
            if parent.parent() == server {
                commands.entity(document).despawn();
            }
        }
        commands
            .entity(server)
            .remove::<Transport>()
            .insert(ServerFailure("language server exited".into()));
    }
}

fn retire(
    documents: Populated<(Entity, &DocumentConnection, &ChildOf), With<Document>>,
    transports: Query<&Transport, With<Server>>,
    mut commands: Commands,
) {
    for (entity, connection, parent) in &documents {
        let identity = transports
            .get(parent.parent())
            .ok()
            .map(|transport| transport.identity);
        if connection.0 != identity {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_stop_server_messages_in_one_frame_do_not_double_despawn_documents() {
        let mut app = App::new();
        app.add_message::<StopServer>().add_systems(Update, stop);
        let server = app.world_mut().spawn(Server).id();
        let document = app
            .world_mut()
            .spawn((Document { version: 1 }, ChildOf(server)))
            .id();
        app.world_mut().write_message(StopServer { server });
        app.world_mut().write_message(StopServer { server });

        app.update();

        assert!(app.world().get::<Stopped>(server).is_some());
        assert!(app.world().get_entity(document).is_err());
    }
}
