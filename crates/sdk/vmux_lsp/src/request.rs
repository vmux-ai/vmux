use std::sync::atomic::AtomicBool;
use std::sync::{Arc, PoisonError, mpsc};
use std::time::Duration;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use serde_json::Value;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, Instant};
use vmux_ecs::{
    OperationBundle, OperationCompleted, OperationState, OperationTarget, OperationTargetRevision,
};

use crate::transport::CancelledWireRequest;
use crate::{Lookup, Set, Stamp, Transport, WireReply};

pub(crate) struct RequestTimeout;

#[derive(Component)]
struct RequestExpired;

pub(crate) struct RequestsPlugin;

impl Plugin for RequestsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<RequestTimeout>::default())
            .add_observer(on_timeout)
            .add_systems(
                Update,
                (arm_deadlines, cancel, collect)
                    .chain()
                    .in_set(Set::Requests),
            );
        if app
            .world_mut()
            .query_filtered::<Entity, With<RequestPolicy>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("LSP request policy"), RequestPolicy::default()));
        }
    }
}

struct RequestCancelGuard {
    transport: Transport,
    id: i64,
    active: Arc<AtomicBool>,
    finished: bool,
}

impl Drop for RequestCancelGuard {
    fn drop(&mut self) {
        if !self.finished {
            let _ = CancelledWireRequest::from((&*self.transport, self.id, self.active.as_ref()));
            self.finished = true;
        }
    }
}

#[derive(Component)]
pub struct PendingCall {
    owner: Entity,
    stamp: Stamp,
    cancel: RequestCancelGuard,
    wire: WireReply,
}

#[derive(Component)]
struct RequestOwner(Entity);

#[derive(Component)]
pub struct RequestPolicy {
    pub timeout: Duration,
}

impl Default for RequestPolicy {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
        }
    }
}

impl From<(Entity, Stamp, Transport, WireReply)> for PendingCall {
    fn from((owner, stamp, transport, wire): (Entity, Stamp, Transport, WireReply)) -> Self {
        let id = wire.id;
        let active = Arc::clone(&wire.active);
        Self {
            owner,
            stamp,
            cancel: RequestCancelGuard {
                transport,
                id,
                active,
                finished: false,
            },
            wire,
        }
    }
}

#[derive(Bundle)]
pub struct PendingCallBundle {
    operation: OperationBundle,
    target: OperationTarget,
    revision: OperationTargetRevision,
    stamp: Stamp,
    owner: RequestOwner,
    call: PendingCall,
}

impl From<PendingCall> for PendingCallBundle {
    fn from(call: PendingCall) -> Self {
        let stamp = call.stamp;
        let owner = call.owner;
        Self {
            operation: OperationBundle::named("lsp.request"),
            target: OperationTarget::new(stamp.document),
            revision: OperationTargetRevision(stamp.version as u64),
            stamp,
            owner: RequestOwner(owner),
            call,
        }
    }
}

#[derive(Component)]
pub struct Response(pub Value);

fn arm_deadlines(
    clock: Option<Res<Clock>>,
    policy: Query<&RequestPolicy>,
    requests: Query<Entity, (Added<PendingCall>, Without<Deadline<RequestTimeout>>)>,
    mut commands: Commands,
) {
    let Some(clock) = clock.as_deref() else {
        return;
    };
    let Ok(policy) = policy.single() else {
        return;
    };
    for entity in &requests {
        commands
            .entity(entity)
            .insert(Deadline::<RequestTimeout>::from((clock, policy.timeout)));
    }
}

fn on_timeout(trigger: On<DeadlineReached<RequestTimeout>>, mut commands: Commands) {
    commands.entity(trigger.entity).try_insert(RequestExpired);
}

fn cancel(
    lookup: Lookup,
    clock: Option<Res<Clock>>,
    mut requests: Query<(
        Entity,
        &mut PendingCall,
        &OperationState,
        Has<RequestExpired>,
        Option<&Deadline<RequestTimeout>>,
    )>,
    responses: Query<(Entity, &Stamp, &RequestOwner), With<Response>>,
    mut commands: Commands,
) {
    for (entity, mut request, state, expired_marker, deadline) in &mut requests {
        let current = lookup.stamp_current(request.owner, &request.stamp);
        let expired = expired_marker
            || clock
                .as_deref()
                .zip(deadline)
                .is_some_and(|(clock, deadline)| Instant::from(clock) >= deadline.at);
        let active = matches!(state, OperationState::Pending | OperationState::Running);
        if current && !expired && active {
            continue;
        }
        if !request.cancel.finished {
            let _ = CancelledWireRequest::from((
                &*request.cancel.transport,
                request.cancel.id,
                request.cancel.active.as_ref(),
            ));
            request.cancel.finished = true;
        }
        if active {
            if current && expired {
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err("language server request timed out".into()),
                });
            } else {
                commands.entity(entity).insert(OperationState::Canceled);
            }
        }
        commands
            .entity(entity)
            .remove::<(PendingCall, Deadline<RequestTimeout>, RequestExpired)>();
    }
    for (entity, stamp, owner) in &responses {
        if !lookup.stamp_current(owner.0, stamp) {
            commands.entity(entity).remove::<Response>();
        }
    }
}

fn collect(mut requests: Query<(Entity, &mut PendingCall)>, mut commands: Commands) {
    for (entity, mut request) in &mut requests {
        let response = match request
            .wire
            .receiver
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .try_recv()
        {
            Ok(response) => response,
            Err(mpsc::TryRecvError::Empty) => continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                if !request.cancel.finished {
                    let _ = CancelledWireRequest::from((
                        &*request.cancel.transport,
                        request.cancel.id,
                        request.cancel.active.as_ref(),
                    ));
                    request.cancel.finished = true;
                }
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err("language server response channel closed".into()),
                });
                commands
                    .entity(entity)
                    .remove::<(PendingCall, Deadline<RequestTimeout>, RequestExpired)>();
                continue;
            }
        };
        request.cancel.finished = true;
        let result = match response.get("error").filter(|error| !error.is_null()) {
            Some(error) => Err(error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("language server rejected the request")
                .to_string()),
            None => Ok(()),
        };
        if result.is_ok() {
            commands.entity(entity).insert(Response(response));
        }
        commands.trigger(OperationCompleted { entity, result });
        commands
            .entity(entity)
            .remove::<(PendingCall, Deadline<RequestTimeout>, RequestExpired)>();
    }
}
