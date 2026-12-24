use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use std::future::IntoFuture;
use std::sync::Arc;
use std::time::Instant;
use tokio::net::UnixListener;
use tokio::sync::mpsc;
use vmux_ecs::TokioTask;
use vmux_ecs::service::{Executor, Operations, Protocols, Register, Remote, Wake};
use vmux_process::{ProcessRuntime, ProcessRuntimeHandle};

pub use super::peer::TrustedDesktop;
use super::peer::{ClientPeer, DesktopPeer, PendingClient};
use crate::platform::{Host, ServicePlatform};
use crate::remote::authorization::AuthorizationChannels;
use crate::remote::client_operation::ClientOperations;
use connection::{Connection, ConnectionRuntime};
use listener::Listener as ListenerDriver;
use vmux_transport::service::RemoteOperationHandle;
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
struct ConnectionInbox(mpsc::UnboundedReceiver<tokio::net::UnixStream>);

#[derive(Component, Clone)]
struct Shutdown(mpsc::Sender<()>);

#[derive(Component)]
pub(super) struct Client;

type DaemonRuntimeState<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Executor,
        &'static Wake,
        &'static ProcessRuntimeHandle,
        &'static Protocols,
        &'static Shutdown,
        &'static StartedAt,
    ),
    With<Daemon>,
>;

type DaemonState<'w, 's> = Single<
    'w,
    's,
    (
        Entity,
        &'static Executor,
        &'static Wake,
        &'static ProcessRuntimeHandle,
        &'static Protocols,
        &'static Shutdown,
        &'static StartedAt,
    ),
    With<Daemon>,
>;

#[derive(SystemParam)]
struct DaemonRuntime<'w, 's> {
    state: DaemonState<'w, 's>,
    inbox: Single<'w, 's, &'static mut ConnectionInbox, With<Daemon>>,
}

impl Plugin for ServiceDaemonPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_process::ProcessPlugin,
            vmux_process::ProcessServicePlugin,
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
                .after(vmux_api::control::ControlCredentialSet),
        );
    }
}

fn prepare(
    daemons: Query<(Entity, &Wake, Has<TrustedDesktop>), With<Daemon>>,
    mut commands: Commands,
) {
    for (entity, wake, configured) in &daemons {
        if !configured {
            commands.entity(entity).insert(TrustedDesktop::current());
        }
        let (processes, process_runtime) = ProcessRuntime::new(wake.0.clone());
        let (client_operations, client_operation_runtime) = ClientOperations::new(wake.0.clone());
        let (authorizations, authorization_runtime) = AuthorizationChannels::open(wake.0.clone());
        commands.entity(entity).insert((
            Name::new("vmux service"),
            ProcessRuntimeHandle(processes),
            Operations(RemoteOperationHandle(Arc::new(client_operations))),
            Protocols::default(),
            Remote::default(),
            authorizations,
            process_runtime,
            client_operation_runtime,
            authorization_runtime,
        ));
    }
}

fn start(
    mut servers: Query<(Entity, &mut SocketListener, &ExitSignal, &Executor, &Wake)>,
    mut commands: Commands,
) {
    for (entity, mut listener, exit, executor, wake) in &mut servers {
        let Some(listener) = listener.0.take() else {
            continue;
        };
        let started_at = StartedAt(Instant::now());
        let (connections, connection_inbox) = mpsc::unbounded_channel();
        let (shutdown, shutdown_inbox) = mpsc::channel(1);
        let listener = ListenerDriver::new(
            listener,
            connections,
            wake.0.clone(),
            shutdown_inbox,
            exit.0.clone(),
        );
        let task = executor.0.spawn(listener.into_future());
        commands
            .entity(entity)
            .remove::<(SocketListener, ExitSignal)>()
            .insert((
                started_at,
                ConnectionInbox(connection_inbox),
                Shutdown(shutdown),
                TokioTask::new(task),
            ));
        let _ = wake.0.send(());
    }
}

fn start_clients(
    mut runtime: DaemonRuntime,
    policies: Query<&TrustedDesktop>,
    mut commands: Commands,
) {
    let (root, _, _, _, _, _, _) = *runtime.state;
    let policy = policies.get(root).ok();
    while let Ok(stream) = runtime.inbox.0.try_recv() {
        let requirement = policy.and_then(|policy| policy.requirement.as_ref());
        let peer = match LocalPeer::inspect(&stream, requirement) {
            Ok(peer) => peer,
            Err(error) => {
                tracing::warn!(%error, "local peer identity unavailable");
                continue;
            }
        };
        let expected_uid = policy
            .map(|policy| policy.uid)
            .unwrap_or_else(Host::effective_uid);
        if peer.uid() != expected_uid {
            tracing::warn!(
                peer_uid = peer.uid(),
                expected_uid,
                "rejected local daemon connection from different UID"
            );
            continue;
        }
        let admitted =
            policy.is_some_and(|policy| peer.uid() == policy.uid && peer.verified_code());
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
    mut clients: Query<(
        Entity,
        &ChildOf,
        &ClientPeer,
        &mut PendingClient,
        Has<DesktopPeer>,
    )>,
    runtimes: DaemonRuntimeState,
    observations: Query<&crate::remote::server::ObservationSource>,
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
        let mut client = ConnectionRuntime::new(
            processes.0.clone(),
            Vec::new(),
            shutdown.0.clone(),
            started_at.0,
        )
        .admitted(admitted)
        .observations(
            observations
                .get(parent.parent())
                .ok()
                .map(|source| source.0.subscribe()),
        );
        for protocol in &protocols.0 {
            client = client.with_local(entity.to_bits(), protocol.0.clone(), peer.0, admitted);
        }
        let connection = Connection::new(stream, client);
        let wake = wake.0.clone();
        let task = executor.0.spawn(async move {
            if let Err(error) = connection.await {
                tracing::error!(%error, "client error");
            }
            let _ = wake.send(());
        });
        commands
            .entity(entity)
            .insert(TokioTask::new(task))
            .remove::<PendingClient>();
    }
}

struct DaemonWaker(mpsc::UnboundedSender<()>);

impl std::task::Wake for DaemonWaker {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.send(());
    }
}

fn reap_clients(
    mut clients: Query<(Entity, &ChildOf, &mut TokioTask), With<Client>>,
    wakes: Query<&Wake, With<Daemon>>,
    mut commands: Commands,
) {
    for (entity, parent, mut task) in &mut clients {
        let waker = wakes
            .get(parent.parent())
            .ok()
            .map(|wake| std::task::Waker::from(Arc::new(DaemonWaker(wake.0.clone()))));
        let finished = match waker.as_ref() {
            Some(waker) => task.poll_outcome(waker).is_some(),
            None => task.is_finished(),
        };
        if finished {
            commands.entity(entity).despawn();
        }
    }
}
