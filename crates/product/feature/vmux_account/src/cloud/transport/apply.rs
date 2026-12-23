use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::DeadlineReached;
use vmux_job::{JobOwner, JobOwnership, JobRequest, JobResult, JobSet};

use super::{NativePeer, Open, PollDelay, Reply, RoundTrip, Transport};
use crate::connection::{
    Authorization, Authorized, Challenge, Grant, PollReady, Registered, Rejected, RemoteAccount,
    SessionToken, Slowed, TransportReady, Verified, Waiting,
};
use crate::wire::Response;
use crate::{Connection, Failure};

pub(super) struct ApplyPlugin;

impl bevy_app::Plugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_poll_delay).add_systems(
            Update,
            (
                receive_open.run_if(any_with_component::<JobResult<Open>>),
                (
                    receive.run_if(any_with_component::<JobResult<RoundTrip>>),
                    translate.run_if(any_with_component::<Reply>),
                )
                    .chain(),
                closed.run_if(any_with_component::<Transport>),
            )
                .in_set(JobSet::Apply),
        );
    }
}

fn receive_open(mut results: Results<Open>, mut commands: Commands) {
    for (entity, mut result, owner, parent) in &mut results {
        if !owner.accepts(parent) {
            continue;
        }
        let value = std::mem::replace(&mut result.0, Err("connection result consumed".into()));
        match value {
            Ok(Ok(peer)) => {
                commands.entity(entity).insert((peer, TransportReady));
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::storage(error)));
            }
        }
        commands
            .entity(entity)
            .remove::<JobResult<Open>>()
            .remove::<JobRequest<Open>>()
            .remove::<Open>();
    }
}

fn receive(mut results: Results<RoundTrip>, mut commands: Commands) {
    for (entity, mut result, owner, parent) in &mut results {
        if !owner.accepts(parent) {
            continue;
        }
        let value = std::mem::replace(&mut result.0, Err("request result consumed".into()));
        let response = match value {
            Ok(response) => response,
            Err(error) => Err(error),
        };
        commands
            .entity(entity)
            .insert(Reply(Some(response)))
            .remove::<JobResult<RoundTrip>>()
            .remove::<JobRequest<RoundTrip>>()
            .remove::<RoundTrip>();
    }
}

fn translate(
    mut replies: Query<(Entity, &mut Reply), With<Connection>>,
    clock: Option<Res<vmux_ecs::time::Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, mut reply) in &mut replies {
        let Some(value) = reply.0.take() else {
            continue;
        };
        let response = match value {
            Ok(response) => response,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::storage(error)))
                    .remove::<Reply>();
                continue;
            }
        };
        let mut target = commands.entity(entity);
        match response {
            Response::DeviceAuthorization {
                device_code,
                user_code,
                verification_uri,
                expires_in_seconds,
                interval_seconds,
            } => {
                if expires_in_seconds == 0 || expires_in_seconds > 900 {
                    target.insert(Rejected(Failure::invalid_store()));
                } else {
                    target.insert((
                        Authorized,
                        Authorization {
                            user_code,
                            verification_uri,
                        },
                        Grant {
                            code: device_code,
                            expires: now + Duration::from_secs(expires_in_seconds),
                            interval: interval_seconds,
                        },
                    ));
                }
            }
            Response::AuthorizationPending => {
                target.insert(Waiting);
            }
            Response::SlowDown => {
                target.insert(Slowed);
            }
            Response::ExpiredToken => {
                target.insert(Rejected(Failure::authorization_expired()));
            }
            Response::AccessDenied => {
                target.insert(Rejected(Failure::access_denied()));
            }
            Response::SignedIn { session_token } => {
                target.insert(SessionToken(session_token));
            }
            Response::DeviceRegistered => {
                target.insert(Registered);
            }
            Response::Challenge { nonce } => {
                target.insert(Challenge(nonce));
            }
            Response::Authenticated => {
                target.insert(Verified);
            }
            Response::NotAuthenticated => {
                target.insert(Rejected(Failure::not_authenticated()));
            }
            Response::Account { id } => {
                target.insert(RemoteAccount(id));
            }
            Response::RegistrationRefused => {
                target.insert(Rejected(Failure::account_mismatch()));
            }
            Response::Entities { .. }
            | Response::Committed(_)
            | Response::Conflict { .. }
            | Response::ProfileRefused => {
                target.insert(Rejected(Failure::invalid_store()));
            }
            Response::Asserted { .. }
            | Response::ControlAccess { .. }
            | Response::ControlRefused
            | Response::ControlUnavailable => {
                target.insert(Rejected(Failure::invalid_store()));
            }
            Response::Busy | Response::Failed | Response::Malformed => {
                target.insert(Rejected(Failure::storage("account request refused".into())));
            }
        }
        target.remove::<Reply>();
    }
}

fn on_poll_delay(
    trigger: On<DeadlineReached<PollDelay>>,
    active: Query<(), With<NativePeer>>,
    mut commands: Commands,
) {
    if active.contains(trigger.entity) {
        commands.entity(trigger.entity).insert(PollReady);
    }
}

fn closed(peers: Query<(Entity, &Transport), With<NativePeer>>, mut commands: Commands) {
    for (entity, peer) in &peers {
        if peer.connection.close_reason().is_some() {
            commands
                .entity(entity)
                .remove::<Transport>()
                .insert(Rejected(Failure::storage(
                    "account connection closed".into(),
                )));
        }
    }
}

type Results<'w, 's, J> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut JobResult<J>,
        &'static JobOwner<J>,
        Option<&'static ChildOf>,
    ),
>;

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};

    #[test]
    fn completing_older_delay_preserves_newer_pending_delay_request() {
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            DeadlinePlugin::<PollDelay>::default(),
            ApplyPlugin,
        ));
        let clock = Clock::fake(1_000);
        app.insert_resource(clock.clone());

        let peer = app
            .world_mut()
            .spawn((
                NativePeer,
                Deadline::<PollDelay>::after(&clock, Duration::from_secs(1)),
            ))
            .id();
        app.update();
        assert!(app.world().get::<PollReady>(peer).is_none());

        app.world_mut()
            .entity_mut(peer)
            .insert(Deadline::<PollDelay>::after(&clock, Duration::from_secs(3)));

        clock.advance(Duration::from_secs(1));
        app.update();
        assert!(app.world().get::<PollReady>(peer).is_none());

        clock.advance(Duration::from_secs(2));
        app.update();
        assert!(app.world().get::<PollReady>(peer).is_some());
    }
}
