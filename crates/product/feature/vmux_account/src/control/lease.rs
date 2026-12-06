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
            (receive, refresh, fail).chain().in_set(Phase::Lease),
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
    mut polls: MessageWriter<PollRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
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
        commands
            .entity(owner.parent())
            .insert(credential)
            .remove::<Unavailable>();
        commands
            .entity(entity)
            .insert((
                Step::Wait,
                NextAt(Instant::now() + Duration::from_secs(120)),
            ))
            .remove::<Reply>();
        polls.write(PollRequest {
            entity,
            seconds: 60,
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
    mut requests: MessageWriter<SendRequest>,
    mut polls: MessageWriter<PollRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, context, step, next) in &peers {
        if matches!(step, Step::Retry) {
            if Instant::now() >= next.0 {
                commands.entity(entity).despawn();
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
        if Instant::now() < next.0 {
            polls.write(PollRequest {
                entity,
                seconds: 60,
            });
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
    mut polls: MessageWriter<PollRequest>,
    mut closes: MessageWriter<crate::cloud::transport::CloseRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, owner, rejected) in &peers {
        commands
            .entity(owner.parent())
            .remove::<Credential>()
            .insert(Unavailable(rejected.0.clone()));
        commands
            .entity(entity)
            .remove::<Rejected>()
            .remove::<Reply>()
            .insert((
                Step::Retry,
                NextAt(Instant::now() + Duration::from_secs(30)),
            ));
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
