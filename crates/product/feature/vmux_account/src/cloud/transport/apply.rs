use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::DeadlineReached;
use vmux_job::{BlockingTaskFailed, JobSet};

use super::{
    NativePeer, Open, OpenOutcome, OpenOwner, PollDelay, Reply, RoundTrip, RoundTripOutcome,
    RoundTripOwner, Transport,
};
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
                receive_open.run_if(
                    any_with_component::<OpenOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<OpenOutcome>>),
                ),
                (
                    receive.run_if(
                        any_with_component::<RoundTripOutcome>
                            .or_else(any_with_component::<BlockingTaskFailed<RoundTripOutcome>>),
                    ),
                    translate.run_if(any_with_component::<Reply>),
                )
                    .chain(),
                closed.run_if(any_with_component::<Transport>),
            )
                .in_set(JobSet::Apply),
        );
    }
}

fn receive_open(mut results: OpenResults, mut commands: Commands) {
    for (entity, outcome, failed, owner, parent) in &mut results {
        commands.entity(entity).remove::<(
            OpenOutcome,
            BlockingTaskFailed<OpenOutcome>,
            OpenOwner,
            Open,
        )>();
        if owner.0 != parent.map(ChildOf::parent) {
            continue;
        }
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("connection result consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        match value {
            Ok(peer) => {
                commands.entity(entity).insert((peer, TransportReady));
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::storage(error)));
            }
        }
    }
}

fn receive(mut results: RoundTripResults, mut commands: Commands) {
    for (entity, outcome, failed, owner, parent) in &mut results {
        commands.entity(entity).remove::<(
            RoundTripOutcome,
            BlockingTaskFailed<RoundTripOutcome>,
            RoundTripOwner,
            RoundTrip,
        )>();
        if owner.0 != parent.map(ChildOf::parent) {
            continue;
        }
        let response = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("request result consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(entity).insert(Reply(Some(response)));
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

type OpenResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static mut OpenOutcome>,
        Option<&'static BlockingTaskFailed<OpenOutcome>>,
        &'static OpenOwner,
        Option<&'static ChildOf>,
    ),
    Or<(With<OpenOutcome>, With<BlockingTaskFailed<OpenOutcome>>)>,
>;

type RoundTripResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static mut RoundTripOutcome>,
        Option<&'static BlockingTaskFailed<RoundTripOutcome>>,
        &'static RoundTripOwner,
        Option<&'static ChildOf>,
    ),
    Or<(
        With<RoundTripOutcome>,
        With<BlockingTaskFailed<RoundTripOutcome>>,
    )>,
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
