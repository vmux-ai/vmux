use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::time::Instant;
use vmux_ecs::{JobWake, Operation};
use vmux_feature::http::Credential;

use super::{
    Context, ControlBroker, Current, NextAt, Peer, Phase, ProvenDevice, Step, StoredKeyPrepared,
    StoredKeyRequest, Unavailable,
};
use crate::cloud::transport::{LocalCertificate, NativePeer, Reply};
use crate::connection::{
    ChallengeSignature, DeviceKey, OpenRequest, Rejected, SendRequest, Server, TransportReady,
};
use crate::wire::{Request, Response};

pub(super) struct SessionPlugin;

impl bevy_app::Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                retire.run_if(any_with_component::<Peer>),
                configure.run_if(any_with_component::<ControlBroker>),
                stored.run_if(any_with_component::<StoredKeyPrepared>),
                open.run_if(any_with_component::<TransportReady>),
                handshake.run_if(any_with_component::<Reply>),
            )
                .chain()
                .in_set(Phase::Session),
        );
    }
}

#[allow(clippy::type_complexity)]
fn retire(
    brokers: Query<(Entity, &ChildOf, &ControlBroker)>,
    peers: Query<
        (
            Entity,
            &ChildOf,
            &Context,
            &Server,
            Option<&LocalCertificate>,
        ),
        With<Peer>,
    >,
    current: Current,
    mut commands: Commands,
) {
    for (entity, owner, context, server, certificate) in &peers {
        let valid = brokers
            .get(owner.parent())
            .ok()
            .and_then(|(_, root, broker)| current.context(root.parent(), &broker.environment))
            .is_some_and(|(now, now_server, now_certificate)| {
                *context == now && *server == now_server && certificate == now_certificate.as_ref()
            });
        if valid {
            continue;
        }
        commands.entity(entity).despawn();
        if let Ok(mut broker) = commands.get_entity(owner.parent()) {
            broker
                .remove::<Credential>()
                .remove::<NextAt>()
                .insert(Unavailable(crate::Failure::not_authenticated()));
        }
    }
}

fn configure(
    brokers: Query<(Entity, &ChildOf, &ControlBroker, Option<&NextAt>)>,
    peers: Query<&ChildOf, With<Peer>>,
    current: Current,
    clock: Option<Res<vmux_ecs::time::Clock>>,
    mut requests: MessageWriter<StoredKeyRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (broker, root, declaration, next) in &brokers {
        if next.is_some_and(|next| next.0 > now)
            || peers.iter().any(|owner| owner.parent() == broker)
        {
            continue;
        }
        let Some((context, server, certificate)) =
            current.context(root.parent(), &declaration.environment)
        else {
            continue;
        };
        let scope = format!("{}/{}/{}", context.local, server, context.generation);
        let data = context.data.clone();
        let entity = commands
            .spawn((
                Operation::bundle("account.control").expect("static operation kind"),
                Peer,
                NativePeer,
                Step::Key,
                context,
                server,
                ChildOf(broker),
            ))
            .id();
        requests.write(StoredKeyRequest {
            entity,
            data,
            scope,
        });
        if let Some(certificate) = certificate {
            commands.entity(entity).insert(certificate);
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn stored(
    mut prepared: Query<(Entity, &Step, &mut StoredKeyPrepared), With<Peer>>,
    mut opens: MessageWriter<OpenRequest>,
    servers: Query<&Server>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, step, mut prepared) in &mut prepared {
        if !matches!(step, Step::Key) {
            continue;
        }
        let Some(result) = prepared.0.take() else {
            continue;
        };
        let key = match result {
            Ok(Some(key)) => key,
            Ok(None) => {
                commands
                    .entity(entity)
                    .insert(Rejected(crate::Failure::not_authenticated()));
                continue;
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(crate::Failure::storage(error)));
                continue;
            }
        };
        let Ok(server) = servers.get(entity) else {
            continue;
        };
        commands
            .entity(entity)
            .insert((DeviceKey::from(key), Step::Open))
            .remove::<StoredKeyPrepared>();
        opens.write(OpenRequest {
            entity,
            server: server.clone(),
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

type OpenedPeers<'w, 's> =
    Query<'w, 's, (Entity, &'static Step, &'static DeviceKey), (With<Peer>, With<TransportReady>)>;

fn open(
    peers: OpenedPeers,
    mut requests: MessageWriter<SendRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, step, key) in &peers {
        if !matches!(step, Step::Open) {
            continue;
        }
        requests.write(SendRequest {
            entity,
            request: Request::Challenge {
                device_id: key.id.to_string(),
            },
        });
        commands
            .entity(entity)
            .insert(Step::Challenge)
            .remove::<TransportReady>();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn handshake(
    mut peers: Query<(Entity, &Context, &Step, &DeviceKey, &mut Reply), With<Peer>>,
    mut requests: MessageWriter<SendRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, context, step, key, mut reply) in &mut peers {
        if !matches!(step, Step::Challenge | Step::Prove) {
            continue;
        }
        let Some(response) = reply.0.take() else {
            continue;
        };
        match (step, response) {
            (Step::Challenge, Ok(Response::Challenge { nonce })) => {
                match ChallengeSignature::try_from((key, nonce.as_str())) {
                    Ok(signature) => {
                        requests.write(SendRequest {
                            entity,
                            request: Request::Authenticate {
                                signature: signature.0,
                            },
                        });
                        commands.entity(entity).insert(Step::Prove);
                    }
                    Err(error) => {
                        commands
                            .entity(entity)
                            .insert(Rejected(crate::Failure::storage(error)));
                    }
                }
            }
            (Step::Prove, Ok(Response::Authenticated)) => {
                requests.write(SendRequest {
                    entity,
                    request: Request::ControlAccess {
                        environment: context.environment.clone(),
                    },
                });
                commands
                    .entity(entity)
                    .insert((Step::Lease, ProvenDevice(key.id)))
                    .remove::<DeviceKey>();
            }
            (_, Err(error)) => {
                commands
                    .entity(entity)
                    .insert(Rejected(crate::Failure::storage(error)));
            }
            _ => {
                commands
                    .entity(entity)
                    .insert(Rejected(crate::Failure::not_authenticated()));
            }
        }
        commands.entity(entity).remove::<Reply>();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}
