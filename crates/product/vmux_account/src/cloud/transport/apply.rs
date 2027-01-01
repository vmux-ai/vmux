use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::time::{Clock, DeadlineReached};
use vmux_job::{JobSet, WorkerTaskFailed};

use super::{
    NativePeer, Open, OpenOutcome, OpenOwner, PollDelay, Reply, RoundTrip, RoundTripOutcome,
    RoundTripOwner, Transport,
};
use crate::connection::{
    Authorization, Authorized, Challenge, Grant, PollReady, Registered, Rejected, RemoteAccount,
    SessionToken, Slowed, TransportReady, Verified, Waiting,
};
use crate::wire::Response;
use crate::{Connection, Failure, FailureKind};

pub(super) struct ApplyPlugin;

impl bevy_app::Plugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_poll_delay).add_systems(
            Update,
            (receive_open, (receive, translate).chain(), closed).in_set(JobSet::Apply),
        );
    }
}

fn receive_open(
    mut results: Populated<
        (
            Entity,
            Option<&mut OpenOutcome>,
            Option<&WorkerTaskFailed<OpenOutcome>>,
            &OpenOwner,
            Option<&ChildOf>,
        ),
        Or<(With<OpenOutcome>, With<WorkerTaskFailed<OpenOutcome>>)>,
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, owner, parent) in &mut results {
        commands
            .entity(entity)
            .remove::<(OpenOutcome, WorkerTaskFailed<OpenOutcome>, OpenOwner, Open)>();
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
                    .insert(Rejected(Failure::from((FailureKind::Storage, error))));
            }
        }
    }
}

fn receive(
    mut results: Populated<
        (
            Entity,
            Option<&mut RoundTripOutcome>,
            Option<&WorkerTaskFailed<RoundTripOutcome>>,
            &RoundTripOwner,
            Option<&ChildOf>,
        ),
        Or<(
            With<RoundTripOutcome>,
            With<WorkerTaskFailed<RoundTripOutcome>>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, owner, parent) in &mut results {
        commands.entity(entity).remove::<(
            RoundTripOutcome,
            WorkerTaskFailed<RoundTripOutcome>,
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
    mut replies: Populated<(Entity, &mut Reply), With<Connection>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
    for (entity, mut reply) in &mut replies {
        let Some(value) = reply.0.take() else {
            continue;
        };
        let response = match value {
            Ok(response) => response,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::from((FailureKind::Storage, error))))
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
                    target.insert(Rejected(Failure::from(FailureKind::InvalidStore)));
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
                target.insert(Rejected(Failure::from(FailureKind::AuthorizationExpired)));
            }
            Response::AccessDenied => {
                target.insert(Rejected(Failure::from(FailureKind::AccessDenied)));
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
                target.insert(Rejected(Failure::from(FailureKind::NotAuthenticated)));
            }
            Response::Account { id } => {
                target.insert(RemoteAccount(id));
            }
            Response::RegistrationRefused => {
                target.insert(Rejected(Failure::from(FailureKind::AccountMismatch)));
            }
            Response::Entities { .. }
            | Response::Committed(_)
            | Response::Conflict { .. }
            | Response::ProfileRefused => {
                target.insert(Rejected(Failure::from(FailureKind::InvalidStore)));
            }
            Response::Asserted { .. }
            | Response::ControlAccess { .. }
            | Response::ControlRefused
            | Response::ControlUnavailable => {
                target.insert(Rejected(Failure::from(FailureKind::InvalidStore)));
            }
            Response::Busy | Response::Failed | Response::Malformed => {
                target.insert(Rejected(Failure::from((
                    FailureKind::Storage,
                    "account request refused".into(),
                ))));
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

fn closed(peers: Populated<(Entity, &Transport), With<NativePeer>>, mut commands: Commands) {
    for (entity, peer) in &peers {
        if peer.connection.close_reason().is_some() {
            commands
                .entity(entity)
                .remove::<Transport>()
                .insert(Rejected(Failure::from((
                    FailureKind::Storage,
                    "account connection closed".into(),
                ))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_ecs::time::{ClockAdvanced, Deadline, DeadlinePlugin, TimePlugin};

    #[test]
    fn completing_older_delay_preserves_newer_pending_delay_request() {
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            DeadlinePlugin::<PollDelay>::default(),
            ApplyPlugin,
        ));
        let clock = Clock::from(1_000);
        app.insert_resource(clock.clone());

        let peer = app
            .world_mut()
            .spawn((
                NativePeer,
                Deadline::<PollDelay>::from((&clock, Duration::from_secs(1))),
            ))
            .id();
        app.update();
        assert!(app.world().get::<PollReady>(peer).is_none());

        app.world_mut()
            .entity_mut(peer)
            .insert(Deadline::<PollDelay>::from((
                &clock,
                Duration::from_secs(3),
            )));

        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
        app.update();
        assert!(app.world().get::<PollReady>(peer).is_none());

        let _ = ClockAdvanced::from((&*clock, Duration::from_secs(2)));
        app.update();
        assert!(app.world().get::<PollReady>(peer).is_some());
    }
}
