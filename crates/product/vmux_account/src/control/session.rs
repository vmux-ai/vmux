use std::time::Instant;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::time::Clock;
use vmux_ecs::{JobWake, OperationBundle, Uuid as Id};
use vmux_flag::http::Credential;

use super::{
    Context, ControlBroker, NextAt, Peer, Phase, ProvenDevice, Step, StoredKeyPrepared,
    StoredKeyRequest, Unavailable,
};
use crate::availability::SecureCredentials;
use crate::cloud::transport::{LocalCertificate, NativePeer, Reply};
use crate::connection::{
    ChallengeSignature, DeviceKey, OpenRequest, Rejected, SendRequest, Server, TransportReady,
};
use crate::wire::{Request, Response};
use crate::{Account, Binding, Location, Root};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SessionStage {
    Setup,
    Connect,
}

pub(super) struct SessionPlugin;

impl bevy_app::Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (SessionStage::Setup, SessionStage::Connect)
                .chain()
                .in_set(Phase::Session),
        )
        .add_systems(
            Update,
            (retire, configure, stored)
                .chain()
                .in_set(SessionStage::Setup),
        )
        .add_systems(
            Update,
            (open, handshake).chain().in_set(SessionStage::Connect),
        );
    }
}

fn retire(
    brokers: Query<(Entity, &ChildOf, &ControlBroker)>,
    peers: Populated<
        (
            Entity,
            &ChildOf,
            &Context,
            &Server,
            Option<&LocalCertificate>,
        ),
        With<Peer>,
    >,
    roots: Query<
        (&Server, &Location, Option<&LocalCertificate>),
        (With<Root>, With<SecureCredentials>),
    >,
    accounts: Query<(Entity, &Id, &Binding, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    mut commands: Commands,
) {
    for (entity, owner, context, server, certificate) in &peers {
        let valid = brokers
            .get(owner.parent())
            .ok()
            .and_then(|(_, root, broker)| {
                let (account, id, binding, _) = accounts.iter().find(|(_, _, _, parent)| {
                    parent.is_some_and(|p| p.parent() == root.parent())
                })?;
                let local = id.0.parse().ok()?;
                let (now_server, location, now_cert) = roots.get(root.parent()).ok()?;
                if !crate::BindingState::from(binding).valid
                    || binding.server != now_server.to_string()
                {
                    return None;
                }
                let remote = Uuid::parse_str(binding.account_id.as_deref()?).ok()?;
                Some((
                    Context {
                        account,
                        local,
                        remote,
                        generation: binding.credential_generation,
                        data: location.0.clone(),
                        environment: broker.environment.clone(),
                    },
                    now_server,
                    now_cert,
                ))
            })
            .is_some_and(|(now, now_server, now_certificate)| {
                *context == now && server == now_server && certificate == now_certificate
            });
        if valid {
            continue;
        }
        commands.entity(entity).despawn();
        if let Ok(mut broker) = commands.get_entity(owner.parent()) {
            broker
                .remove::<Credential>()
                .remove::<NextAt>()
                .insert(Unavailable(crate::Failure::from(
                    crate::FailureKind::NotAuthenticated,
                )));
        }
    }
}

fn configure(
    brokers: Populated<(Entity, &ChildOf, &ControlBroker, Option<&NextAt>)>,
    peers: Query<&ChildOf, With<Peer>>,
    roots: Query<
        (&Server, &Location, Option<&LocalCertificate>),
        (With<Root>, With<SecureCredentials>),
    >,
    accounts: Query<(Entity, &Id, &Binding, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    clock: Option<Res<Clock>>,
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
        let Some((account, id, binding, _)) = accounts
            .iter()
            .find(|(_, _, _, parent)| parent.is_some_and(|p| p.parent() == root.parent()))
        else {
            continue;
        };
        let Ok(local) = id.0.parse() else {
            continue;
        };
        let Ok((server, location, certificate)) = roots.get(root.parent()) else {
            continue;
        };
        if !crate::BindingState::from(binding).valid || binding.server != server.to_string() {
            continue;
        }
        let Some(remote) = binding
            .account_id
            .as_deref()
            .and_then(|s| Uuid::parse_str(s).ok())
        else {
            continue;
        };
        let context = Context {
            account,
            local,
            remote,
            generation: binding.credential_generation,
            data: location.0.clone(),
            environment: declaration.environment.clone(),
        };
        let scope = format!("{}/{}/{}", context.local, server, context.generation);
        let data = context.data.clone();
        let entity = commands
            .spawn((
                OperationBundle::named("account.control"),
                Peer,
                NativePeer,
                Step::Key,
                context,
                server.clone(),
                ChildOf(broker),
            ))
            .id();
        requests.write(StoredKeyRequest {
            entity,
            data,
            scope,
        });
        if let Some(certificate) = certificate {
            commands.entity(entity).insert(certificate.clone());
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn stored(
    mut prepared: Populated<(Entity, &Step, &mut StoredKeyPrepared), With<Peer>>,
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
                    .insert(Rejected(crate::Failure::from(
                        crate::FailureKind::NotAuthenticated,
                    )));
                continue;
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(crate::Failure::from((
                        crate::FailureKind::Storage,
                        error,
                    ))));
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

fn open(
    peers: Populated<(Entity, &Step, &DeviceKey), (With<Peer>, With<TransportReady>)>,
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
    mut peers: Populated<(Entity, &Context, &Step, &DeviceKey, &mut Reply), With<Peer>>,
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
                            .insert(Rejected(crate::Failure::from((
                                crate::FailureKind::Storage,
                                error,
                            ))));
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
                    .insert(Rejected(crate::Failure::from((
                        crate::FailureKind::Storage,
                        error,
                    ))));
            }
            _ => {
                commands
                    .entity(entity)
                    .insert(Rejected(crate::Failure::from(
                        crate::FailureKind::NotAuthenticated,
                    )));
            }
        }
        commands.entity(entity).remove::<Reply>();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}
