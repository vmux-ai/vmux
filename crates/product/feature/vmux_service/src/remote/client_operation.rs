use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use tokio::sync::{mpsc, oneshot};
use vmux_api::session::ClientOpId;
use vmux_ecs::SequenceCounter;
use vmux_ecs::channel::SpawnSender;
use vmux_transport::service::RemoteOperationHandle;

use crate::wake::ServiceWake;

#[vmux_ecs::channels]
#[derive(Clone)]
pub(crate) struct ClientOperations {
    claims: SpawnSender<ClaimClientOperation>,
    releases: SpawnSender<ReleaseClientOperation>,
}

impl ClientOperations {
    pub(crate) fn new(wake: mpsc::UnboundedSender<()>) -> (Self, impl Bundle) {
        let (senders, receivers) = Self::open_with_waker(ServiceWake::waker(wake));
        (
            senders,
            (
                SequenceCounter::<ClientOperationOrder>::default(),
                receivers,
            ),
        )
    }
}

impl From<ClientOperations> for RemoteOperationHandle {
    fn from(operations: ClientOperations) -> Self {
        let claims = operations.claims;
        let releases = operations.releases;
        Self::new(
            move |id| {
                let claims = claims.clone();
                Box::pin(async move {
                    let (response, receiver) = oneshot::channel();
                    if claims
                        .send(ClaimClientOperation {
                            id,
                            response: Some(response),
                        })
                        .is_err()
                    {
                        return false;
                    }
                    receiver.await.unwrap_or(false)
                })
            },
            move |id| {
                let releases = releases.clone();
                Box::pin(async move {
                    let (response, receiver) = oneshot::channel();
                    if releases
                        .send(ReleaseClientOperation {
                            id,
                            response: Some(response),
                        })
                        .is_err()
                    {
                        return;
                    }
                    let _ = receiver.await;
                })
            },
        )
    }
}

#[derive(Component)]
struct ClaimClientOperation {
    id: ClientOpId,
    response: Option<oneshot::Sender<bool>>,
}

#[derive(Component)]
struct ReleaseClientOperation {
    id: ClientOpId,
    response: Option<oneshot::Sender<()>>,
}

pub struct ClientOperationPlugin;

impl Plugin for ClientOperationPlugin {
    fn build(&self, app: &mut App) {
        ClientOperations::add_channels(app);
        app.add_systems(
            Update,
            (
                release_client_operations,
                ApplyDeferred,
                claim_client_operations,
            )
                .chain(),
        );
    }
}

#[derive(Component, Clone, Eq, PartialEq)]
struct ClientOperationId(ClientOpId);

impl ClientOperationId {
    const MAX_ENTRIES: usize = 4096;
}

#[derive(Component, Clone, Copy)]
struct ClientOperationSequence(u64);

#[derive(Clone, Copy)]
pub(crate) struct ClientOperationOrder;

fn release_client_operations(
    operations: Query<(Entity, &ClientOperationId)>,
    mut requests: Populated<(Entity, &mut ReleaseClientOperation)>,
    mut commands: Commands,
) {
    let mut removed = Vec::new();
    for (request_entity, mut request) in &mut requests {
        for (operation_entity, operation) in &operations {
            if operation.0 != request.id || removed.contains(&operation_entity) {
                continue;
            }
            commands.entity(operation_entity).despawn();
            removed.push(operation_entity);
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(());
        }
        commands.entity(request_entity).despawn();
    }
}

fn claim_client_operations(
    operations: Query<(Entity, &ClientOperationId, &ClientOperationSequence)>,
    mut counter: Single<&mut SequenceCounter<ClientOperationOrder>>,
    mut requests: Populated<(Entity, &mut ClaimClientOperation)>,
    mut commands: Commands,
) {
    let mut claimed = Vec::new();
    for (entity, id, order) in &operations {
        claimed.push((entity, id.0.clone(), order.0));
    }

    for (request_entity, mut request) in &mut requests {
        let accepted = !claimed.iter().any(|(_, id, _)| *id == request.id);
        if accepted {
            if claimed.len() >= ClientOperationId::MAX_ENTRIES
                && let Some((oldest, _)) = claimed
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, (_, _, order))| *order)
            {
                let (entity, _, _) = claimed.swap_remove(oldest);
                commands.entity(entity).despawn();
            }
            let order = {
                let c = &mut counter;
                let value = c.next;
                c.next = c.next.saturating_add(1);
                value
            };
            let entity = commands
                .spawn((
                    Name::new(format!("client operation {}", request.id.as_str())),
                    ClientOperationId(request.id.clone()),
                    ClientOperationSequence(order),
                ))
                .id();
            claimed.push((entity, request.id.clone(), order));
        }
        if let Some(response) = request.response.take() {
            let _ = response.send(accepted);
        }
        commands.entity(request_entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    struct ClientOperationFixture {
        app: App,
        _operations: ClientOperations,
    }

    impl ClientOperationFixture {
        fn new() -> Self {
            let (wake, _wake_inbox) = mpsc::unbounded_channel();
            let (operations, runtime) = ClientOperations::new(wake);
            let mut app = App::new();
            app.add_plugins(ClientOperationPlugin);
            app.world_mut()
                .spawn((Name::new("remote client operations"), runtime));
            Self {
                app,
                _operations: operations,
            }
        }

        fn claim(&mut self, id: ClientOpId) -> bool {
            let (response, mut receiver) = tokio::sync::oneshot::channel();
            self.app.world_mut().spawn(ClaimClientOperation {
                id,
                response: Some(response),
            });
            self.app.update();
            receiver.try_recv().unwrap()
        }

        fn release(&mut self, id: ClientOpId) {
            let (response, mut receiver) = tokio::sync::oneshot::channel();
            self.app.world_mut().spawn(ReleaseClientOperation {
                id,
                response: Some(response),
            });
            self.app.update();
            receiver.try_recv().unwrap();
        }
    }

    #[test]
    fn client_operations_are_entities_with_bounded_claims() {
        let mut fixture = ClientOperationFixture::new();

        let first = ClientOpId::new("first");
        assert!(fixture.claim(first.clone()));
        assert!(!fixture.claim(first.clone()));

        fixture.release(first);
        assert!(fixture.claim(ClientOpId::new("first")));

        for index in 0..ClientOperationId::MAX_ENTRIES {
            assert!(fixture.claim(ClientOpId::new(format!("op-{index}"))));
        }
        let world = fixture.app.world_mut();
        let mut query = world.query::<&ClientOperationId>();
        let count = query.iter(world).count();
        assert_eq!(count, ClientOperationId::MAX_ENTRIES);
    }
}
