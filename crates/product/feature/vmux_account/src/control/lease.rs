use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use vmux_ecs::{JobWake, Revision};
use vmux_feature::http::Credential;

use super::{Context, ControlBroker, NextAt, Peer, Phase, ProvenDevice, Step, Unavailable};
use crate::cloud::transport::Reply;
use crate::connection::{PollReady, PollRequest, Rejected, SendRequest};
use crate::wire::{Request, Response};

pub(super) struct LeasePlugin;

impl bevy_app::Plugin for LeasePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                receive.run_if(any_with_component::<Reply>),
                refresh.run_if(any_with_component::<PollReady>),
                fail.run_if(any_with_component::<Rejected>),
            )
                .chain()
                .in_set(Phase::Lease)
                .run_if(any_with_component::<Peer>),
        );
    }
}

type LeaseReplies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Context,
        &'static Step,
        &'static ProvenDevice,
        &'static mut Reply,
    ),
    With<Peer>,
>;

fn receive(
    mut peers: LeaseReplies,
    mut sources: Query<&mut Revision, With<ControlBroker>>,
    clock: Option<Res<vmux_ecs::time::Clock>>,
    mut polls: MessageWriter<PollRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let clock_now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, owner, context, step, device, mut reply) in &mut peers {
        if !matches!(step, Step::Lease) {
            continue;
        }
        let Some(response) = reply.0.take() else {
            continue;
        };
        let (token, account_id, device_id, workspace_id, environment, expires_at) = match response {
            Ok(Response::ControlAccess {
                token,
                account_id,
                device_id,
                workspace_id,
                environment,
                expires_at,
            }) => (
                token,
                account_id,
                device_id,
                workspace_id,
                environment,
                expires_at,
            ),
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(crate::Failure::storage(error)));
                continue;
            }
            _ => {
                commands
                    .entity(entity)
                    .insert(Rejected(crate::Failure::access_denied()));
                continue;
            }
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(u64::MAX, |elapsed| elapsed.as_secs());
        if account_id != context.remote
            || device_id != device.0
            || environment != context.environment
            || expires_at <= now
            || expires_at > now.saturating_add(300)
        {
            commands
                .entity(entity)
                .insert(Rejected(crate::Failure::not_authenticated()));
            continue;
        }
        let Ok(credential) = Credential::from_lease(vmux_api::control::ControlLease {
            token,
            account_id,
            device_id,
            workspace_id,
            environment,
            expires_at,
        }) else {
            commands
                .entity(entity)
                .insert(Rejected(crate::Failure::not_authenticated()));
            continue;
        };
        let Ok(mut revision) = sources.get_mut(owner.parent()) else {
            continue;
        };
        let Some(next) = revision.0.checked_add(1) else {
            commands
                .entity(entity)
                .insert(Rejected(crate::Failure::not_authenticated()));
            continue;
        };
        revision.0 = next;
        let ttl = expires_at.saturating_sub(now);
        let refresh_in = (ttl * 4 / 5).max(1);
        commands
            .entity(owner.parent())
            .insert(credential)
            .remove::<Unavailable>();
        commands
            .entity(entity)
            .insert((
                Step::Wait,
                NextAt(clock_now + Duration::from_secs(refresh_in)),
            ))
            .remove::<Reply>();
        polls.write(PollRequest {
            entity,
            seconds: refresh_in.min(60),
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

type ReadyPeers<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Context, &'static Step, &'static NextAt),
    (With<Peer>, With<PollReady>),
>;

fn refresh(
    peers: ReadyPeers,
    clock: Option<Res<vmux_ecs::time::Clock>>,
    mut requests: MessageWriter<SendRequest>,
    mut polls: MessageWriter<PollRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, context, step, next) in &peers {
        if matches!(step, Step::Retry) {
            commands.entity(entity).remove::<PollReady>();
            if now >= next.0 {
                commands.entity(entity).despawn();
            } else {
                let remaining = next.0.saturating_duration_since(now);
                let seconds = remaining
                    .as_secs()
                    .saturating_add(u64::from(remaining.subsec_nanos() > 0))
                    .max(1);
                polls.write(PollRequest { entity, seconds });
            }
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
            continue;
        }
        if !matches!(step, Step::Wait) {
            continue;
        }
        commands.entity(entity).remove::<PollReady>();
        if now < next.0 {
            let remaining = next.0.saturating_duration_since(now);
            let seconds = remaining
                .as_secs()
                .saturating_add(u64::from(remaining.subsec_nanos() > 0))
                .clamp(1, 60);
            polls.write(PollRequest { entity, seconds });
        } else {
            requests.write(SendRequest {
                entity,
                request: Request::ControlAccess {
                    environment: context.environment.clone(),
                },
            });
            commands.entity(entity).insert(Step::Lease);
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn fail(
    peers: Query<(Entity, &ChildOf, &Rejected), With<Peer>>,
    clock: Option<Res<vmux_ecs::time::Clock>>,
    mut polls: MessageWriter<PollRequest>,
    mut closes: MessageWriter<crate::cloud::transport::CloseRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, owner, rejected) in &peers {
        commands
            .entity(owner.parent())
            .remove::<Credential>()
            .insert(Unavailable(rejected.0.clone()));
        commands
            .entity(entity)
            .remove::<Rejected>()
            .remove::<Reply>()
            .remove::<PollReady>()
            .insert((Step::Retry, NextAt(now + Duration::from_secs(30))));
        closes.write(crate::cloud::transport::CloseRequest { entity });
        polls.write(PollRequest {
            entity,
            seconds: 30,
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};
    use uuid::Uuid;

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
    fn retry_reschedules_remaining_delay_on_early_poll_ready_without_spinning() {
        let counter = Arc::new(CountWake(AtomicUsize::new(0)));
        let mut app = App::new();
        app.add_message::<SendRequest>()
            .add_message::<PollRequest>()
            .add_message::<crate::cloud::transport::CloseRequest>()
            .insert_resource(JobWake(Waker::from(counter.clone())))
            .add_plugins(LeasePlugin);
        let broker = app
            .world_mut()
            .spawn(ControlBroker {
                environment: "prod".into(),
            })
            .id();
        let account = app.world_mut().spawn_empty().id();
        let peer = app
            .world_mut()
            .spawn((
                Peer,
                ChildOf(broker),
                Context {
                    account,
                    local: Uuid::new_v4(),
                    remote: Uuid::new_v4(),
                    generation: 1,
                    data: PathBuf::from("/tmp/vmux-test"),
                    environment: "prod".into(),
                },
                Step::Lease,
                Rejected(crate::Failure::storage("boom".into())),
                PollReady,
            ))
            .id();

        app.update();
        assert!(matches!(app.world().get::<Step>(peer), Some(Step::Retry)));
        assert!(app.world().get::<PollReady>(peer).is_none());

        app.world_mut()
            .resource_mut::<bevy_ecs::message::Messages<PollRequest>>()
            .clear();
        counter.0.store(0, Ordering::SeqCst);
        app.world_mut()
            .entity_mut(peer)
            .insert((NextAt(Instant::now() + Duration::from_secs(10)), PollReady));
        app.update();
        let scheduled: Vec<(Entity, u64)> = app
            .world()
            .resource::<bevy_ecs::message::Messages<PollRequest>>()
            .iter_current_update_messages()
            .map(|request| (request.entity, request.seconds))
            .collect();
        assert_eq!(scheduled.len(), 1);
        assert_eq!(scheduled[0].0, peer);
        assert!((1..=11).contains(&scheduled[0].1));
        assert!(app.world().get_entity(peer).is_ok());
        assert!(app.world().get::<PollReady>(peer).is_none());
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);

        counter.0.store(0, Ordering::SeqCst);
        app.update();
        assert!(app.world().get_entity(peer).is_ok());
        assert_eq!(counter.0.load(Ordering::SeqCst), 0);

        app.world_mut()
            .entity_mut(peer)
            .insert((NextAt(Instant::now() - Duration::from_secs(1)), PollReady));
        app.update();
        assert!(app.world().get_entity(peer).is_err());
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);
    }
}
