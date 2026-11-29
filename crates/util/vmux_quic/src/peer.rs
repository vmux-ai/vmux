use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bytes::Bytes;
use quinn::{Connection, Incoming};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use vmux_channel::ChannelWake;
use vmux_ecs::{Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownSet};
use vmux_transport::framing::LengthPrefixed;

use crate::driver::ServerRuntime;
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
pub struct QuicPeer {
    pub(crate) remote_addr: SocketAddr,
    pub(crate) alpn: Option<Vec<u8>>,
    pub(crate) connection: Connection,
    pub(crate) streams: Arc<Mutex<PeerStreams>>,
    pub(crate) runtime: Handle,
    pub(crate) max_frame_bytes: usize,
}

impl QuicPeer {
    pub fn remote_addr(&self) -> SocketAddr {
        self.remote_addr
    }

    pub fn alpn(&self) -> Option<&[u8]> {
        self.alpn.as_deref()
    }

    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    pub fn send_frame(&self, payload: Bytes) -> bool {
        if self.is_closed() || u32::try_from(payload.len()).is_err() {
            return false;
        }
        let sent = match self.streams.lock() {
            Ok(mut streams) => streams.try_send_latest(&payload),
            Err(_) => return false,
        };
        if sent {
            return true;
        }
        let connection = self.connection.clone();
        let max_frame_bytes = self.max_frame_bytes;
        self.runtime.spawn(async move {
            let Ok((mut send_stream, _recv_stream)) = connection.open_bi().await else {
                return;
            };
            let codec = LengthPrefixed::new(max_frame_bytes);
            if codec.write(&mut send_stream, &payload).await.is_ok() {
                let _ = send_stream.finish();
            }
        });
        true
    }

    pub fn send_frame_on(&self, stream_id: u64, payload: Bytes) -> bool {
        if self.is_closed() || u32::try_from(payload.len()).is_err() {
            return false;
        }
        match self.streams.lock() {
            Ok(mut streams) => streams.send_on(stream_id, payload),
            Err(_) => false,
        }
    }

    pub fn finish_stream(&self, stream_id: u64) -> bool {
        match self.streams.lock() {
            Ok(mut streams) => streams.remove(stream_id),
            Err(_) => false,
        }
    }

    pub fn close(&self, code: u32, reason: &[u8]) {
        if let Ok(mut streams) = self.streams.lock() {
            streams.clear();
        }
        self.connection.close(code.into(), reason);
    }

    pub fn is_closed(&self) -> bool {
        self.connection.close_reason().is_some()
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
    outbound: HashMap<u64, mpsc::UnboundedSender<Bytes>>,
    latest: Option<u64>,
}

impl PeerStreams {
    pub(crate) fn insert(&mut self, stream_id: u64, sender: mpsc::UnboundedSender<Bytes>) {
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
        if sender.send(payload).is_ok() {
            return true;
        }
        self.remove(stream_id);
        false
    }

    fn try_send_latest(&mut self, payload: &Bytes) -> bool {
        let Some(stream_id) = self.latest else {
            return false;
        };
        self.send_on(stream_id, payload.clone())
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
        if let Some(wake) = &wake {
            runtime.bind_waker(&wake.0);
        }
        runtime.stop_accepting();
        commands.entity(entity).remove::<QuicServerBound>();
        let has_peers = peers.iter().any(|parent| parent.parent() == entity);
        if has_peers || runtime.active_tasks() > 0 {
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
        if !has_children && runtime.active_tasks() == 0 {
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
        runtime.close_endpoint();
        commands
            .entity(entity)
            .try_remove::<(ServerRuntime, QuicServerBound, ShutdownBarrier)>();
    }
}
