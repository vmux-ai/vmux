use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{
    Commands, Component, Entity, Message, MessageReader, Name, On, Query, SystemSet,
};
use serde_json::Value;
use vmux_ecs::channel::{ChannelReceived, ChannelSender};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, Instant};

use crate::wire::{ErrorCode, JsonRpcReply, RequestId};

struct ServerRequestTimeout;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ServerRequestExpired;

pub struct ServerRequestPlugin;

impl Plugin for ServerRequestPlugin {
    fn build(&self, app: &mut App) {
        ServerInputSender::add_channels(app);
        app.add_plugins(DeadlinePlugin::<ServerRequestTimeout>::default())
            .add_systems(PreStartup, spawn_input)
            .add_message::<ServerReply>()
            .add_observer(on_apply_edit)
            .add_observer(on_server_log)
            .add_observer(on_timeout)
            .configure_sets(
                Update,
                (
                    ServerRequestSet::Receive,
                    ServerRequestSet::Answer,
                    ServerRequestSet::Reply,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                answer_server_requests.in_set(ServerRequestSet::Reply),
            );
    }
}

fn spawn_input(mut commands: Commands) {
    let (sender, receivers) = ServerInputSender::open();
    commands.spawn((Name::new("LSP server input"), sender, receivers));
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ServerRequestSet {
    Receive,
    Answer,
    Reply,
}

#[vmux_ecs::channels]
#[derive(Component, Clone)]
pub struct ServerInputSender {
    pub apply_edits: ChannelSender<ApplyEditInput>,
    pub logs: ChannelSender<ServerLogInput>,
    #[channel(default)]
    pub server: Option<Entity>,
    #[channel(default)]
    pub transport: Option<uuid::Uuid>,
}

impl Default for ServerInputSender {
    fn default() -> Self {
        Self::open().0
    }
}

pub struct ApplyEditInput {
    pub reply: ReplyHandle,
    pub root: PathBuf,
    pub params: lsp_types::ApplyWorkspaceEditParams,
    pub server: Option<Entity>,
    pub transport: Option<uuid::Uuid>,
}

pub struct ServerLogInput {
    pub level: lsp_types::MessageType,
    pub text: String,
}

#[derive(Clone)]
pub struct ReplyHandle {
    pub id: RequestId,
    pub outgoing: mpsc::SyncSender<Value>,
}

pub struct ErrorReplySent;

impl From<(&ReplyHandle, ErrorCode)> for ErrorReplySent {
    fn from((reply, code): (&ReplyHandle, ErrorCode)) -> Self {
        let _ = reply
            .outgoing
            .try_send(JsonRpcReply::from((&reply.id, code)).0);
        Self
    }
}

#[derive(Component)]
pub struct ServerRequestPending {
    reply: ReplyHandle,
    frames: u32,
    server: Option<Entity>,
    transport: Option<uuid::Uuid>,
}

impl ServerRequestPending {
    const MAX_FRAMES: u32 = 180;
    const MAX_WAIT: Duration = Duration::from_secs(5);
}

#[derive(Component)]
pub struct AwaitingApplyEdit {
    pub root: PathBuf,
    pub params: lsp_types::ApplyWorkspaceEditParams,
    pub server: Option<Entity>,
    pub transport: Option<uuid::Uuid>,
}

#[derive(Message)]
pub struct ServerReply {
    pub request: Entity,
    pub result: Value,
}

fn on_apply_edit(
    mut received: On<ChannelReceived<ApplyEditInput>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let Some(input) = received.event_mut().item.take() else {
        return;
    };
    let mut spawned = commands.spawn((
        ServerRequestPending {
            reply: input.reply,
            frames: 0,
            server: input.server,
            transport: input.transport,
        },
        AwaitingApplyEdit {
            root: input.root,
            params: input.params,
            server: input.server,
            transport: input.transport,
        },
    ));
    if let Some(clock) = clock.as_deref() {
        spawned.insert(Deadline::<ServerRequestTimeout>::from((
            clock,
            ServerRequestPending::MAX_WAIT,
        )));
    }
}

fn on_timeout(trigger: On<DeadlineReached<ServerRequestTimeout>>, mut commands: Commands) {
    commands.entity(trigger.entity).insert(ServerRequestExpired);
}

fn on_server_log(mut received: On<ChannelReceived<ServerLogInput>>) {
    let Some(input) = received.event_mut().item.take() else {
        return;
    };
    match input.level {
        lsp_types::MessageType::ERROR => tracing::error!("lsp: {}", input.text),
        lsp_types::MessageType::WARNING => tracing::warn!("lsp: {}", input.text),
        _ => tracing::info!("lsp: {}", input.text),
    }
}

fn answer_server_requests(
    mut replies: MessageReader<ServerReply>,
    mut pending: Query<(
        Entity,
        &mut ServerRequestPending,
        Has<ServerRequestExpired>,
        Option<&Deadline<ServerRequestTimeout>>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
    lookup: crate::Lookup,
) {
    let mut answered = HashSet::new();
    for reply in replies.read() {
        let Ok((entity, request, _, _)) = pending.get(reply.request) else {
            continue;
        };
        if request.server.is_some_and(|server| {
            !request
                .transport
                .is_some_and(|identity| lookup.transport_current(server, identity))
        }) {
            let _ = ErrorReplySent::from((&request.reply, ErrorCode::RequestCancelled));
        } else {
            let _ = request
                .reply
                .outgoing
                .try_send(JsonRpcReply::from((&request.reply.id, reply.result.clone())).0);
        }
        commands.entity(entity).despawn();
        answered.insert(entity);
    }
    for (entity, mut request, expired_marker, deadline) in &mut pending {
        if answered.contains(&entity) {
            continue;
        }
        let current = request.server.is_none_or(|server| {
            request
                .transport
                .is_some_and(|identity| lookup.transport_current(server, identity))
        });
        let expired = expired_marker
            || clock
                .as_deref()
                .zip(deadline)
                .is_some_and(|(clock, deadline)| Instant::from(clock) >= deadline.at);
        if current && !expired {
            request.frames += 1;
            if request.frames <= ServerRequestPending::MAX_FRAMES {
                continue;
            }
        }
        let _ = ErrorReplySent::from((&request.reply, ErrorCode::RequestCancelled));
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use bevy_ecs::component::StorageType;

    use super::*;

    struct Harness {
        app: App,
        outgoing: mpsc::Receiver<Value>,
        inputs: ServerInputSender,
    }

    impl Harness {
        fn start() -> Self {
            let mut app = App::new();
            app.add_plugins((
                (
                    bevy_app::TaskPoolPlugin::default(),
                    bevy_time::TimePlugin,
                    vmux_test::TestCorePlugins,
                ),
                ServerRequestPlugin,
            ));
            app.update();
            let inputs = {
                let world = app.world_mut();
                let mut senders = world.query::<&ServerInputSender>();
                senders.single(world).unwrap().clone()
            };
            let (tx, outgoing) = mpsc::sync_channel(64);
            let reply = ReplyHandle {
                id: RequestId::Number(1000),
                outgoing: tx,
            };
            inputs
                .apply_edits
                .send(ApplyEditInput {
                    reply,
                    root: PathBuf::from("/tmp/project"),
                    server: None,
                    transport: None,
                    params: lsp_types::ApplyWorkspaceEditParams {
                        label: None,
                        edit: lsp_types::WorkspaceEdit::default(),
                    },
                })
                .unwrap();
            Self {
                app,
                outgoing,
                inputs,
            }
        }

        fn pending(&mut self) -> Option<Entity> {
            let mut q = self
                .app
                .world_mut()
                .query_filtered::<Entity, With<ServerRequestPending>>();
            q.iter(self.app.world()).next()
        }
    }

    #[test]
    fn a_server_request_becomes_a_pending_entity() {
        let mut h = Harness::start();
        h.app.update();
        assert!(
            h.pending().is_some(),
            "request should be awaiting an answer"
        );
        assert!(
            h.outgoing.try_recv().is_err(),
            "nothing may be sent before a system answers"
        );
    }

    #[test]
    fn answering_replies_with_the_servers_own_id_and_despawns() {
        let mut h = Harness::start();
        h.app.update();
        let request = h.pending().expect("pending request");
        h.app.world_mut().write_message(ServerReply {
            request,
            result: serde_json::json!({ "applied": true }),
        });
        h.app.update();

        let sent = h
            .outgoing
            .try_recv()
            .expect("a reply must reach the server");
        assert_eq!(sent["id"], 1000);
        assert_eq!(sent["result"]["applied"], true);
        assert!(h.pending().is_none(), "answered request should despawn");
    }

    #[test]
    fn an_unanswered_request_expires_rather_than_hanging_the_server() {
        let mut h = Harness::start();
        for _ in 0..ServerRequestPending::MAX_FRAMES + 2 {
            h.app.update();
        }
        let sent = h.outgoing.try_recv().expect("expiry must still answer");
        assert_eq!(sent["error"]["code"], -32800);
        assert!(h.pending().is_none(), "expired request should despawn");
    }

    #[test]
    fn a_request_answered_as_it_expires_is_replied_to_once() {
        let mut h = Harness::start();
        for _ in 0..ServerRequestPending::MAX_FRAMES {
            h.app.update();
        }
        let request = h.pending().expect("still pending on the last good frame");
        h.app.world_mut().write_message(ServerReply {
            request,
            result: serde_json::json!({ "applied": true }),
        });
        h.app.update();

        assert_eq!(h.outgoing.try_recv().unwrap()["result"]["applied"], true);
        assert!(
            h.outgoing.try_recv().is_err(),
            "expiry must not answer a request that was already answered"
        );
    }

    #[test]
    fn a_log_event_spawns_no_request() {
        let mut h = Harness::start();
        h.inputs
            .logs
            .send(ServerLogInput {
                level: lsp_types::MessageType::ERROR,
                text: "boom".to_string(),
            })
            .unwrap();
        h.app.update();
        let mut q = h
            .app
            .world_mut()
            .query_filtered::<Entity, With<ServerRequestPending>>();
        assert_eq!(q.iter(h.app.world()).count(), 1, "only the ApplyEdit");
    }

    #[test]
    fn server_request_expired_uses_sparse_set_storage() {
        let mut world = World::new();
        let id = world.register_component::<ServerRequestExpired>();
        assert_eq!(
            world.components().get_info(id).unwrap().storage_type(),
            StorageType::SparseSet
        );
    }
}
