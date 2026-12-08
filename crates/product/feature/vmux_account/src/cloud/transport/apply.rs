use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_job::{JobOwner, JobOwnerOps, JobRequest, JobResult, JobSet};

use super::{Delay, NativePeer, Open, Reply, RoundTrip, Transport};
use crate::connection::{
    Authorization, Authorized, Challenge, Grant, PollReady, Registered, Rejected, RemoteAccount,
    SessionToken, Slowed, TransportReady, Verified, Waiting,
};
use crate::wire::Response;
use crate::{Connection, Failure};

pub(super) struct ApplyPlugin;

impl bevy_app::Plugin for ApplyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                receive_open,
                (receive, translate).chain(),
                receive_delay,
                closed,
            )
                .in_set(JobSet::Apply),
        );
    }
}

fn receive_open(mut results: Results<Open>, mut commands: Commands) {
    for (entity, mut result, owner, parent) in &mut results {
        if !JobOwnerOps(owner).accepts(parent) {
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
        if !JobOwnerOps(owner).accepts(parent) {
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

fn translate(mut replies: Query<(Entity, &mut Reply), With<Connection>>, mut commands: Commands) {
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
                            expires: Instant::now() + Duration::from_secs(expires_in_seconds),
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

type DelayResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut JobResult<Delay>,
        &'static JobOwner<Delay>,
        Option<&'static ChildOf>,
        Has<JobRequest<Delay>>,
    ),
>;

fn receive_delay(mut results: DelayResults, wake: Option<Res<JobWake>>, mut commands: Commands) {
    for (entity, mut result, owner, parent, has_pending_request) in &mut results {
        if !JobOwnerOps(owner).accepts(parent) {
            continue;
        }
        let value = std::mem::replace(&mut result.0, Err("poll result consumed".into()));
        if matches!(value, Ok(Ok(()))) && has_pending_request {
            commands.entity(entity).remove::<JobResult<Delay>>();
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
            continue;
        }
        match value {
            Ok(Ok(())) => {
                commands.entity(entity).insert(PollReady);
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::storage(error)));
            }
        }
        commands
            .entity(entity)
            .remove::<JobResult<Delay>>()
            .remove::<JobRequest<Delay>>()
            .remove::<Delay>();
    }
}

fn closed(peers: Query<(Entity, &Transport), With<NativePeer>>, mut commands: Commands) {
    for (entity, peer) in &peers {
        if peer.connection.close_reason().is_some() {
            commands.entity(entity).insert(Rejected(Failure::storage(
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
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};

    use super::*;

    struct CountWake(AtomicUsize);

    impl Wake for CountWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn completing_older_delay_preserves_newer_pending_delay_request() {
        let counter = Arc::new(CountWake(AtomicUsize::new(0)));
        let mut app = App::new();
        app.insert_resource(JobWake(Waker::from(counter.clone())))
            .add_plugins((vmux_job::JobPlugin::<Delay>::default(), ApplyPlugin));

        let peer = app
            .world_mut()
            .spawn((
                vmux_ecs::Operation::bundle("account.poll").unwrap(),
                NativePeer,
                Delay(1),
                JobRequest(Delay(1)),
            ))
            .id();

        app.update();
        assert!(app.world().get::<JobRequest<Delay>>(peer).is_none());

        app.world_mut()
            .entity_mut(peer)
            .insert((Delay(0), JobRequest(Delay(0))));
        counter.0.store(0, Ordering::SeqCst);

        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            let active_captures = app
                .world_mut()
                .query::<&vmux_job::JobCapture>()
                .iter(app.world())
                .count();
            if active_captures == 0 {
                break;
            }
            assert!(Instant::now() < deadline, "older delay did not complete");
            std::thread::sleep(Duration::from_millis(10));
        }

        assert_eq!(
            app.world()
                .get::<JobRequest<Delay>>(peer)
                .map(|req| req.0.0),
            Some(0)
        );
        assert!(app.world().get::<PollReady>(peer).is_none());
        assert!(counter.0.load(Ordering::SeqCst) > 0);

        let ready_deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if app.world().get::<PollReady>(peer).is_some() {
                break;
            }
            assert!(
                Instant::now() < ready_deadline,
                "newer delay did not produce PollReady"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.world().get::<JobRequest<Delay>>(peer).is_none());
    }
}
