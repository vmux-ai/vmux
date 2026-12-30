use std::future::IntoFuture;
use std::sync::Arc;
use std::task::{Wake as TaskWake, Waker};
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;
use vmux_api::control::ControlCredentialSet;
use vmux_contract::service::{Operations, Protocols, Remote};
use vmux_ecs::{AsyncTaskHandle, AsyncTaskOutcome, SequenceCounter};
use vmux_process::{Runtime, RuntimeHandle, Service};
use vmux_transport::{Executor, Register, Wake};

pub use super::peer::TrustedDesktop;
use super::peer::{ClientPeer, DesktopPeer, PendingClient};
use crate::platform::EffectiveUid;
use crate::remote::authorization::{
    AuthorizationAuthorityBundle, RemoteAuthorizationStore, RemoteAuthorizations,
};
use crate::remote::client_operation::{ClientOperationOrder, ClientOperations};
use crate::remote::server::ObservationSource;
use crate::wake::ServiceWake;
use connection::{Connection, ConnectionRuntime};
use listener::Listener as ListenerDriver;
use vmux_transport::service::{
    BoundLocalProtocol, LocalConnection, RemoteOperationHandle, ServiceProtocolHandle,
};
use vmux_transport::service_peer::LocalPeer;

mod connection;
mod listener;
#[cfg(test)]
mod tests;

pub struct ServiceDaemonPlugin;

#[derive(Component)]
pub struct Daemon;

#[derive(Component)]
pub struct SocketListener(pub Option<UnixListener>);

#[derive(Component)]
pub struct ExitSignal(pub mpsc::Sender<()>);

#[derive(SystemSet, Clone, Debug, Hash, PartialEq, Eq)]
struct Launch;

#[derive(Component, Clone, Copy)]
struct StartedAt(Instant);

#[derive(Component)]
struct ConnectionInbox(mpsc::UnboundedReceiver<UnixStream>);

#[derive(Component, Clone)]
struct Shutdown(mpsc::Sender<()>);

#[derive(Component)]
pub(super) struct Client;

impl Plugin for ServiceDaemonPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_process::ProcessPlugin,
            crate::remote::RemotePlugin,
            super::control::ControlPlugin,
            super::inspect::DaemonInspectPlugin,
        ))
        .configure_sets(Update, (Register, Launch).chain())
        .add_systems(Startup, prepare)
        .add_systems(
            Update,
            (
                start.in_set(Launch),
                ApplyDeferred,
                start_clients,
                dispatch_clients,
            )
                .chain(),
        )
        .add_systems(
            Update,
            reap_clients
                .after(dispatch_clients)
                .after(ControlCredentialSet),
        );
    }
}

fn prepare(
    daemons: Populated<(Entity, &Wake, Has<TrustedDesktop>), With<Daemon>>,
    mut commands: Commands,
) {
    for (entity, wake, configured) in &daemons {
        if !configured {
            commands.entity(entity).insert(TrustedDesktop::default());
        }
        let (processes, process_runtime) = Runtime::new(wake.0.clone());
        let (client_operations, client_operation_receivers) =
            ClientOperations::open_with_waker(Waker::from(ServiceWake(wake.0.clone())));
        let client_operation_runtime = (
            client_operation_receivers,
            SequenceCounter::<ClientOperationOrder>::default(),
        );
        let (authorizations, auth_receivers) =
            RemoteAuthorizations::open_with_waker(Waker::from(ServiceWake(wake.0.clone())));
        let authorization_runtime = (
            AuthorizationAuthorityBundle::from(RemoteAuthorizationStore::default().path),
            auth_receivers,
        );
        commands.entity(entity).insert((
            Name::new("vmux service"),
            RuntimeHandle(processes.clone()),
            Operations(RemoteOperationHandle::from(client_operations)),
            Protocols(vec![ServiceProtocolHandle::from(Service::from(processes))]),
            Remote::default(),
            authorizations,
            process_runtime,
            client_operation_runtime,
            authorization_runtime,
        ));
    }
}

fn start(
    mut servers: Populated<(Entity, &mut SocketListener, &ExitSignal, &Executor, &Wake)>,
    mut commands: Commands,
) {
    for (entity, mut listener, exit, executor, wake) in &mut servers {
        let Some(listener) = listener.0.take() else {
            continue;
        };
        let started_at = StartedAt(Instant::now());
        let (connections, connection_inbox) = mpsc::unbounded_channel();
        let (shutdown, shutdown_inbox) = mpsc::channel(1);
        let listener = ListenerDriver {
            listener,
            connections,
            wake: wake.0.clone(),
            shutdown: shutdown_inbox,
            exit: exit.0.clone(),
        };
        let task = executor.0.spawn(listener.into_future());
        commands
            .entity(entity)
            .remove::<(SocketListener, ExitSignal)>()
            .insert((
                started_at,
                ConnectionInbox(connection_inbox),
                Shutdown(shutdown),
                AsyncTaskHandle::from(task),
            ));
        let _ = wake.0.send(());
    }
}

fn start_clients(
    mut daemon: Single<
        (Entity, &mut ConnectionInbox),
        (
            With<Daemon>,
            With<Executor>,
            With<Wake>,
            With<RuntimeHandle>,
            With<Protocols>,
            With<Shutdown>,
            With<StartedAt>,
        ),
    >,
    policies: Query<&TrustedDesktop>,
    mut commands: Commands,
) {
    let (root, inbox) = &mut *daemon;
    let root = *root;
    let policy = policies.get(root).ok();
    while let Ok(stream) = inbox.0.try_recv() {
        let requirement = policy.and_then(|policy| policy.requirement.as_ref());
        let peer = match LocalPeer::try_from((&stream, requirement)) {
            Ok(peer) => peer,
            Err(error) => {
                tracing::warn!(%error, "local peer identity unavailable");
                continue;
            }
        };
        let expected_uid = policy
            .map(|policy| policy.uid)
            .unwrap_or_else(|| EffectiveUid::from(()).0);
        if peer.uid != expected_uid {
            tracing::warn!(
                peer_uid = peer.uid,
                expected_uid,
                "rejected local daemon connection from different UID"
            );
            continue;
        }
        let admitted = policy.is_some_and(|policy| peer.uid == policy.uid && peer.verified_code);
        let mut client = commands.spawn((
            Name::new("service client"),
            Client,
            ChildOf(root),
            ClientPeer(peer),
            PendingClient(Some(stream)),
        ));
        if admitted {
            client.insert(DesktopPeer);
        }
    }
}

fn dispatch_clients(
    mut clients: Populated<(
        Entity,
        &ChildOf,
        &ClientPeer,
        &mut PendingClient,
        Has<DesktopPeer>,
    )>,
    runtimes: Query<
        (
            Entity,
            &Executor,
            &Wake,
            &RuntimeHandle,
            &Protocols,
            &Shutdown,
            &StartedAt,
        ),
        With<Daemon>,
    >,
    observations: Query<&ObservationSource>,
    mut commands: Commands,
) {
    for (entity, parent, peer, mut pending, admitted) in &mut clients {
        let Ok((_, executor, wake, processes, protocols, shutdown, started_at)) =
            runtimes.get(parent.parent())
        else {
            continue;
        };
        let Some(stream) = pending.0.take() else {
            continue;
        };
        let mut bound_protocols = Vec::with_capacity(protocols.0.len());
        for protocol in &protocols.0 {
            bound_protocols.push(ServiceProtocolHandle::from(BoundLocalProtocol {
                handle: protocol,
                local: LocalConnection {
                    client: entity.to_bits(),
                    peer: peer.0,
                    admitted,
                },
            }));
        }
        let client = ConnectionRuntime {
            processes: processes.0.clone(),
            protocols: bound_protocols,
            shutdown: shutdown.0.clone(),
            started_at: started_at.0,
            observations: observations
                .get(parent.parent())
                .ok()
                .map(|source| source.0.subscribe()),
            admitted,
        };
        let connection = Connection {
            stream,
            runtime: client,
        };
        let wake = wake.0.clone();
        let task = executor.0.spawn(async move {
            if let Err(error) = connection.await {
                tracing::error!(%error, "client error");
            }
            let _ = wake.send(());
        });
        commands
            .entity(entity)
            .insert(AsyncTaskHandle::from(task))
            .remove::<PendingClient>();
    }
}

struct DaemonWaker(mpsc::UnboundedSender<()>);

impl TaskWake for DaemonWaker {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.send(());
    }
}

fn reap_clients(
    mut clients: Populated<(Entity, &ChildOf, &mut AsyncTaskHandle), With<Client>>,
    wakes: Query<&Wake, With<Daemon>>,
    mut commands: Commands,
) {
    for (entity, parent, mut task) in &mut clients {
        let waker = wakes
            .get(parent.parent())
            .ok()
            .map(|wake| Waker::from(Arc::new(DaemonWaker(wake.0.clone()))));
        let finished = match waker.as_ref() {
            Some(waker) => AsyncTaskOutcome::try_from((&mut *task, waker)).is_ok(),
            None => task.0.as_ref().is_none_or(|handle| handle.is_finished()),
        };
        if finished {
            commands.entity(entity).despawn();
        }
    }
}
