use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::Waker;
use std::time::Duration;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bytes::Bytes;
use quinn::{Connection, Endpoint, Incoming};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use vmux_ecs::AsyncTaskHandle;
use vmux_ecs::channel::ChannelWake;
use vmux_ecs::{Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownSet};

use super::{HandshakeSet, QuicServerBound, QuicServerSet};

pub(super) struct PeerLifecyclePlugin;

impl Plugin for PeerLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                notify_disconnections
                    .in_set(QuicServerSet::Receive)
                    .after(HandshakeSet),
                (send_frames, close_peers, reap)
                    .chain()
                    .in_set(QuicServerSet::Reap),
            ),
        )
        .add_systems(PostUpdate, sync_shutdown_barriers)
        .add_systems(Shutdown, begin_shutdown.in_set(ShutdownSet::Drain))
        .add_systems(
            ShutdownComplete,
            finish_shutdown.in_set(ShutdownSet::Complete),
        );
    }
}

#[derive(Component)]
pub(super) struct ServerRuntime {
    pub(super) endpoint: Endpoint,
    pub(super) runtime: Handle,
    pub(super) accept_task: Option<AsyncTaskHandle>,
    pub(super) shutdown: watch::Sender<bool>,
    pub(super) active_tasks: Arc<AtomicUsize>,
    pub(super) drain_waker: watch::Sender<Option<Waker>>,
    pub(super) max_peers: usize,
    pub(super) max_frame_bytes: usize,
    pub(super) handshake_timeout: Duration,
    pub(super) framed_streams: bool,
}

impl Drop for ServerRuntime {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
        if let Some(task) = self.accept_task.take() {
            task.abort();
        }
        self.endpoint.set_server_config(None);
        self.endpoint.close(0u32.into(), b"server stopped");
    }
}

#[derive(Component)]
pub struct QuicPeer {
    pub remote_addr: SocketAddr,
    pub alpn: Option<Vec<u8>>,
    pub connection: Connection,
    pub max_frame_bytes: usize,
    pub(super) send_tx: mpsc::Sender<(Option<u64>, Bytes)>,
    pub(super) finish_tx: mpsc::Sender<u64>,
    pub(super) clear_tx: watch::Sender<bool>,
}

impl Drop for QuicPeer {
    fn drop(&mut self) {
        if self.connection.close_reason().is_none() {
            self.connection.close(0u32.into(), b"peer removed");
        }
        let _ = self.clear_tx.send(true);
    }
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuicPeerConnected {
    pub server: Entity,
    pub peer: Entity,
    pub remote_addr: SocketAddr,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct QuicFrameReceived {
    pub server: Entity,
    pub peer: Entity,
    pub stream_id: u64,
    pub payload: Bytes,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct QuicPeerDisconnected {
    pub server: Entity,
    pub peer: Entity,
    pub reason: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct QuicSendFrame {
    pub peer: Entity,
    pub stream_id: Option<u64>,
    pub payload: Bytes,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuicSendRejected {
    pub peer: Entity,
    pub stream_id: Option<u64>,
    pub payload_bytes: usize,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuicFinishStream {
    pub peer: Entity,
    pub stream_id: u64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct QuicClosePeer {
    pub peer: Entity,
    pub code: u32,
    pub reason: Bytes,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PendingHandshake;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PeerClosing;

#[derive(Message)]
pub(super) struct IncomingAttempt {
    pub(super) server: Entity,
    pub(super) incoming: Option<Incoming>,
}

#[derive(Message)]
pub(super) struct HandshakeOutcome {
    pub(super) server: Entity,
    pub(super) peer: Entity,
    pub(super) result: Option<Result<Connection, String>>,
}

#[derive(Message)]
pub(super) struct PeerClosed {
    pub(super) server: Entity,
    pub(super) peer: Entity,
    pub(super) reason: String,
}

pub(super) type PeerSlotFilter = (
    Or<(With<QuicPeer>, With<PendingHandshake>)>,
    Without<PeerClosing>,
);

fn send_frames(
    mut sends: MessageReader<QuicSendFrame>,
    mut finishes: MessageReader<QuicFinishStream>,
    peers: Query<&QuicPeer>,
    mut rejected: MessageWriter<QuicSendRejected>,
) {
    for frame in sends.read() {
        let payload_bytes = frame.payload.len();
        let Ok(peer) = peers.get(frame.peer) else {
            rejected.write(QuicSendRejected {
                peer: frame.peer,
                stream_id: frame.stream_id,
                payload_bytes,
            });
            continue;
        };
        let valid = peer.connection.close_reason().is_none()
            && payload_bytes <= peer.max_frame_bytes
            && u32::try_from(payload_bytes).is_ok();
        if !valid
            || peer
                .send_tx
                .try_send((frame.stream_id, frame.payload.clone()))
                .is_err()
        {
            rejected.write(QuicSendRejected {
                peer: frame.peer,
                stream_id: frame.stream_id,
                payload_bytes,
            });
        }
    }
    for finish in finishes.read() {
        if let Ok(peer) = peers.get(finish.peer) {
            let _ = peer.finish_tx.try_send(finish.stream_id);
        }
    }
}

fn close_peers(mut closes: MessageReader<QuicClosePeer>, peers: Query<&QuicPeer>) {
    for close in closes.read() {
        if let Ok(peer) = peers.get(close.peer) {
            peer.connection.close(close.code.into(), &close.reason);
            let _ = peer.clear_tx.send(true);
        }
    }
}

fn notify_disconnections(
    mut closed: PopulatedMessageReader<PeerClosed>,
    peers: Query<(), (With<QuicPeer>, Without<PeerClosing>)>,
    mut disconnected: MessageWriter<QuicPeerDisconnected>,
    mut commands: Commands,
) {
    for event in closed.read() {
        if !peers.contains(event.peer) {
            continue;
        }
        disconnected.write(QuicPeerDisconnected {
            server: event.server,
            peer: event.peer,
            reason: event.reason.clone(),
        });
        commands.entity(event.peer).insert(PeerClosing);
    }
}

fn reap(closing: Populated<Entity, With<PeerClosing>>, mut commands: Commands) {
    for entity in &closing {
        commands.entity(entity).try_despawn();
    }
}

fn begin_shutdown(
    mut servers: Query<(Entity, &mut ServerRuntime)>,
    handshakes: Query<(Entity, &ChildOf), With<PendingHandshake>>,
    peers: Query<&ChildOf, With<QuicPeer>>,
    wake: Option<Res<ChannelWake>>,
    mut commands: Commands,
) {
    for (entity, _) in &handshakes {
        commands.entity(entity).try_despawn();
    }
    for (entity, mut runtime) in &mut servers {
        if let Some(wake) = &wake {
            runtime.drain_waker.send_replace(Some(wake.0.clone()));
        }
        let _ = runtime.shutdown.send(true);
        if let Some(task) = runtime.accept_task.take() {
            task.abort();
        }
        runtime.endpoint.set_server_config(None);
        commands.entity(entity).remove::<QuicServerBound>();
        let has_peers = peers.iter().any(|parent| parent.parent() == entity);
        if has_peers || runtime.active_tasks.load(Ordering::Acquire) > 0 {
            commands.entity(entity).insert(ShutdownBarrier);
        }
    }
}

fn sync_shutdown_barriers(
    servers: Populated<(Entity, &ServerRuntime), With<ShutdownBarrier>>,
    slots: Query<&ChildOf, PeerSlotFilter>,
    mut commands: Commands,
) {
    for (entity, runtime) in &servers {
        let has_children = slots.iter().any(|parent| parent.parent() == entity);
        if !has_children && runtime.active_tasks.load(Ordering::Acquire) == 0 {
            commands.entity(entity).remove::<ShutdownBarrier>();
        }
    }
}

fn finish_shutdown(
    handshakes: Query<Entity, With<PendingHandshake>>,
    peers: Query<Entity, With<QuicPeer>>,
    mut servers: Query<(Entity, &mut ServerRuntime)>,
    mut commands: Commands,
) {
    for entity in &handshakes {
        commands.entity(entity).try_despawn();
    }
    for entity in &peers {
        commands.entity(entity).try_despawn();
    }
    for (entity, mut runtime) in &mut servers {
        let _ = runtime.shutdown.send(true);
        if let Some(task) = runtime.accept_task.take() {
            task.abort();
        }
        runtime.endpoint.set_server_config(None);
        runtime.endpoint.close(0u32.into(), b"server stopped");
        commands
            .entity(entity)
            .try_remove::<(ServerRuntime, QuicServerBound, ShutdownBarrier)>();
    }
}
