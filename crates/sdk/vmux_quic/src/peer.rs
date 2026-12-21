use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Duration;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bytes::Bytes;
use quinn::{Connection, Endpoint, Incoming};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use vmux_channel::ChannelWake;
use vmux_ecs::{Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownSet};
use vmux_task::TokioTask;

use crate::{HandshakeSet, QuicServerBound, QuicServerSet};

pub(crate) struct PeerLifecyclePlugin;

impl Plugin for PeerLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                notify_disconnections
                    .in_set(QuicServerSet::Receive)
                    .after(HandshakeSet),
                reap.in_set(QuicServerSet::Reap),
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
pub(crate) struct ServerRuntime {
    pub(crate) endpoint: Endpoint,
    pub(crate) runtime: Handle,
    pub(crate) accept_task: Option<TokioTask>,
    pub(crate) shutdown: watch::Sender<bool>,
    pub(crate) active_tasks: Arc<AtomicUsize>,
    pub(crate) drain_waker: Arc<Mutex<Option<Waker>>>,
    pub(crate) max_peers: usize,
    pub(crate) max_frame_bytes: usize,
    pub(crate) handshake_timeout: Duration,
    pub(crate) framed_streams: bool,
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
    pub(crate) streams: Arc<Mutex<PeerStreams>>,
    pub(crate) open_bi_tx: mpsc::Sender<Bytes>,
    pub(crate) max_frame_bytes: usize,
}

#[derive(SystemParam)]
pub struct QuicPeerIo<'w, 's> {
    peers: Query<'w, 's, &'static QuicPeer>,
}

impl QuicPeerIo<'_, '_> {
    pub fn send_frame(&self, peer: Entity, payload: Bytes) -> bool {
        let Ok(peer) = self.peers.get(peer) else {
            return false;
        };
        if peer.connection.close_reason().is_some()
            || payload.len() > peer.max_frame_bytes
            || u32::try_from(payload.len()).is_err()
        {
            return false;
        }
        let sent = match peer.streams.lock() {
            Ok(mut streams) => streams.try_send_latest(&payload),
            Err(_) => return false,
        };
        if sent {
            return true;
        }
        peer.open_bi_tx.try_send(payload).is_ok()
    }

    pub fn send_frame_on(&self, peer: Entity, stream_id: u64, payload: Bytes) -> bool {
        let Ok(peer) = self.peers.get(peer) else {
            return false;
        };
        if peer.connection.close_reason().is_some()
            || payload.len() > peer.max_frame_bytes
            || u32::try_from(payload.len()).is_err()
        {
            return false;
        }
        match peer.streams.lock() {
            Ok(mut streams) => streams.send_on(stream_id, payload),
            Err(_) => false,
        }
    }

    pub fn finish_stream(&self, peer: Entity, stream_id: u64) -> bool {
        let Ok(peer) = self.peers.get(peer) else {
            return false;
        };
        match peer.streams.lock() {
            Ok(mut streams) => streams.remove(stream_id),
            Err(_) => false,
        }
    }

    pub fn close(&self, peer: Entity, code: u32, reason: &[u8]) {
        let Ok(peer) = self.peers.get(peer) else {
            return;
        };
        if let Ok(mut streams) = peer.streams.lock() {
            streams.clear();
        }
        peer.connection.close(code.into(), reason);
    }

    pub fn is_closed(&self, peer: Entity) -> bool {
        self.peers
            .get(peer)
            .map_or(true, |peer| peer.connection.close_reason().is_some())
    }
}

impl Drop for QuicPeer {
    fn drop(&mut self) {
        if let Ok(mut streams) = self.streams.lock() {
            streams.clear();
        }
        if self.connection.close_reason().is_none() {
            self.connection.close(0u32.into(), b"peer removed");
        }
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

#[derive(Default)]
pub(crate) struct PeerStreams {
    outbound: HashMap<u64, mpsc::Sender<Bytes>>,
    latest: Option<u64>,
}

impl PeerStreams {
    pub(crate) fn insert(&mut self, stream_id: u64, sender: mpsc::Sender<Bytes>) {
        self.outbound.insert(stream_id, sender);
        self.latest = Some(stream_id);
    }

    pub(crate) fn remove(&mut self, stream_id: u64) -> bool {
        let removed = self.outbound.remove(&stream_id).is_some();
        if self.latest == Some(stream_id) {
            self.latest = self.outbound.keys().copied().max();
        }
        removed
    }

    fn send_on(&mut self, stream_id: u64, payload: Bytes) -> bool {
        let Some(sender) = self.outbound.get(&stream_id) else {
            return false;
        };
        match sender.try_send(payload) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => false,
            Err(mpsc::error::TrySendError::Closed(_)) => {
                self.remove(stream_id);
                false
            }
        }
    }

    fn try_send_latest(&mut self, payload: &Bytes) -> bool {
        while let Some(stream_id) = self.latest {
            let Some(sender) = self.outbound.get(&stream_id) else {
                self.remove(stream_id);
                continue;
            };
            match sender.try_send(payload.clone()) {
                Ok(()) => return true,
                Err(mpsc::error::TrySendError::Full(_)) => return false,
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    self.remove(stream_id);
                }
            }
        }
        false
    }

    pub(crate) fn clear(&mut self) {
        self.outbound.clear();
        self.latest = None;
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PendingHandshake;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PeerClosing;

#[derive(Message)]
pub(crate) struct IncomingAttempt {
    pub(crate) server: Entity,
    pub(crate) incoming: Option<Incoming>,
}

#[derive(Message)]
pub(crate) struct HandshakeOutcome {
    pub(crate) server: Entity,
    pub(crate) peer: Entity,
    pub(crate) result: Option<Result<Connection, String>>,
}

#[derive(Message)]
pub(crate) struct PeerClosed {
    pub(crate) server: Entity,
    pub(crate) peer: Entity,
    pub(crate) reason: String,
}

pub(crate) type PeerSlots<'w, 's> = Query<
    'w,
    's,
    &'static ChildOf,
    (
        Or<(With<QuicPeer>, With<PendingHandshake>)>,
        Without<PeerClosing>,
    ),
>;

fn notify_disconnections(
    mut closed: MessageReader<PeerClosed>,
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

fn reap(closing: Query<Entity, With<PeerClosing>>, mut commands: Commands) {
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
        if let Some(wake) = &wake
            && let Ok(mut guard) = runtime.drain_waker.lock()
        {
            *guard = Some(wake.0.clone());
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
    servers: Query<(Entity, &ServerRuntime), With<ShutdownBarrier>>,
    slots: PeerSlots,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn try_send_latest_skips_dead_stream_and_delivers_on_next_live_stream() {
        let mut streams = PeerStreams::default();
        let (tx0, mut rx0) = mpsc::channel(8);
        let (tx4, rx4) = mpsc::channel(8);
        streams.insert(0, tx0);
        streams.insert(4, tx4);
        drop(rx4);

        let payload = Bytes::from_static(b"hello");
        assert!(streams.try_send_latest(&payload));
        assert_eq!(streams.latest, Some(0));
        assert_eq!(rx0.try_recv().unwrap(), payload);
    }
}
