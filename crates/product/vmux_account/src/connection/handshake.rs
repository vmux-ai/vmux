use std::net::IpAddr;
use std::time::Instant;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::record::Scope;
use vmux_ecs::time::Clock;
use vmux_ecs::{EntityTarget, Revision};

use super::{
    Authorization, Authorized, Challenge, ChallengeSignature, Connection, ConnectionError,
    DeviceKey, Flow, Grant, KeyPrepared, KeyRequest, PendingBinding, Phase, PollReady, PollRequest,
    PublicKeyHex, Registered, Rejected, RemoteAccount, SendRequest, Server, SessionToken, Slowed,
    TransportReady, Verified, Waiting,
};
use crate::wire::Request;
use crate::{Account, Binding, Failure, FailureKind, LinkRequest, Location, Root};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum HandshakeStage {
    Prepare,
    Authorize,
    Authenticate,
    Finalize,
}

pub(super) struct HandshakePlugin;

impl bevy_app::Plugin for HandshakePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                HandshakeStage::Prepare,
                HandshakeStage::Authorize,
                HandshakeStage::Authenticate,
                HandshakeStage::Finalize,
            )
                .chain()
                .in_set(Flow::Progress),
        )
        .add_systems(
            Update,
            (guard, key, prepare)
                .chain()
                .in_set(HandshakeStage::Prepare),
        )
        .add_systems(
            Update,
            (authorize, poll, register)
                .chain()
                .in_set(HandshakeStage::Authorize),
        )
        .add_systems(
            Update,
            (challenge, verify, lookup)
                .chain()
                .in_set(HandshakeStage::Authenticate),
        )
        .add_systems(
            Update,
            (bind, reject).chain().in_set(HandshakeStage::Finalize),
        );
    }
}

#[derive(Component)]
struct Reusing;

#[derive(Component)]
struct PreparingKey;

fn guard(
    connections: Populated<
        (
            Entity,
            &EntityTarget<Account>,
            &Scope,
            &Phase,
            &Server,
            &Revision,
            Option<&RemoteAccount>,
        ),
        With<Connection>,
    >,
    accounts: Query<(&vmux_ecs::Uuid, Option<&Binding>), With<Account>>,
    mut commands: Commands,
) {
    for (entity, target, scope, phase, server, generation, remote) in &connections {
        let Ok((id, binding)) = accounts.get(vmux_ecs::EntityTargetOps(*target).entity()) else {
            commands.entity(entity).despawn();
            continue;
        };
        if id.0 != scope.0.to_string() {
            commands.entity(entity).despawn();
            continue;
        }
        if *phase == Phase::Connected
            && !binding.is_some_and(|binding| {
                binding.server == server.to_string()
                    && binding.credential_generation == generation.0
                    && remote.is_some_and(|remote| {
                        binding.account_id.as_deref() == Some(remote.0.to_string().as_str())
                    })
            })
        {
            commands.entity(entity).despawn();
        }
    }
}

fn key(
    connected: Populated<
        (Entity, &Scope, &Server, &Revision, &Location),
        (
            With<Connection>,
            With<TransportReady>,
            Without<PreparingKey>,
        ),
    >,
    mut requests: MessageWriter<KeyRequest>,
    mut commands: Commands,
) {
    for (entity, scope, server, generation, location) in &connected {
        requests.write(KeyRequest {
            entity,
            data: location.0.clone(),
            scope: format!("{}/{}/{}", scope.0, server, generation.0),
        });
        commands.entity(entity).insert(PreparingKey);
    }
}

fn prepare(
    mut ready: Populated<(Entity, &mut KeyPrepared), (With<Connection>, With<TransportReady>)>,
    mut send: MessageWriter<SendRequest>,
    mut commands: Commands,
) {
    for (entity, mut prepared) in &mut ready {
        let Some(result) = prepared.0.take() else {
            continue;
        };
        let key = match result {
            Ok(key) => key,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::from((FailureKind::Storage, error))));
                continue;
            }
        };
        let request = if key.reused {
            commands
                .entity(entity)
                .insert((Reusing, Phase::Challenging));
            Request::Challenge {
                device_id: key.id.to_string(),
            }
        } else {
            commands.entity(entity).insert(Phase::Authorizing);
            Request::AuthorizeDevice
        };
        commands
            .entity(entity)
            .insert(DeviceKey::from(key))
            .remove::<KeyPrepared>();
        send.write(SendRequest { entity, request });
    }
}

fn authorize(
    ready: Populated<
        (Entity, &Phase, &Grant, &Authorization, &Server),
        (With<Connection>, With<Authorized>),
    >,
    mut polls: MessageWriter<PollRequest>,
    mut commands: Commands,
) {
    for (entity, phase, grant, authorization, server) in &ready {
        if *phase != Phase::Authorizing {
            continue;
        }
        let valid = url::Url::parse(&authorization.verification_uri).is_ok_and(|url| {
            let local_server = server.host == "localhost"
                || server
                    .host
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback());
            let local_uri = match url.host() {
                Some(url::Host::Domain(host)) => host == "localhost",
                Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
                Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
                None => false,
            };
            (url.scheme() == "https"
                || url.scheme() == "http"
                    && matches!(vmux_profile::BUILD_PROFILE, "dev" | "local")
                    && local_server
                    && local_uri)
                && url.host_str().is_some()
                && url.username().is_empty()
                && url.password().is_none()
        });
        if !valid
            || authorization.user_code.is_empty()
            || authorization.user_code.len() > 64
            || grant.code.is_empty()
            || grant.code.len() > 4096
            || grant.interval == 0
            || grant.interval > 60
        {
            commands
                .entity(entity)
                .insert(Rejected(Failure::from(FailureKind::InvalidStore)));
            continue;
        }
        commands
            .entity(entity)
            .insert(Phase::AwaitingApproval)
            .remove::<Authorized>();
        polls.write(PollRequest {
            entity,
            seconds: grant.interval,
        });
    }
}

fn poll(
    mut pending: Populated<
        (
            Entity,
            &Phase,
            &mut Grant,
            Has<Waiting>,
            Has<Slowed>,
            Has<PollReady>,
        ),
        With<Connection>,
    >,
    clock: Option<Res<Clock>>,
    mut polls: MessageWriter<PollRequest>,
    mut send: MessageWriter<SendRequest>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, phase, mut grant, waiting, slowed, ready) in &mut pending {
        if *phase != Phase::AwaitingApproval {
            continue;
        }
        if now >= grant.expires {
            commands
                .entity(entity)
                .insert(Rejected(Failure::from(FailureKind::AuthorizationExpired)));
            continue;
        }
        if waiting || slowed {
            if slowed {
                grant.interval = (grant.interval + 5).min(60);
            }
            commands
                .entity(entity)
                .remove::<Waiting>()
                .remove::<Slowed>();
            polls.write(PollRequest {
                entity,
                seconds: grant.interval,
            });
        } else if ready {
            commands.entity(entity).remove::<PollReady>();
            send.write(SendRequest {
                entity,
                request: Request::Token {
                    device_code: grant.code.clone(),
                },
            });
        }
    }
}

fn register(
    ready: Populated<(Entity, &Phase, &SessionToken, &DeviceKey), With<Connection>>,
    mut send: MessageWriter<SendRequest>,
    mut commands: Commands,
) {
    for (entity, phase, token, key) in &ready {
        if *phase != Phase::AwaitingApproval {
            continue;
        }
        let public_key = match PublicKeyHex::try_from(key) {
            Ok(key) => key.0,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::from((FailureKind::Storage, error))));
                continue;
            }
        };
        send.write(SendRequest {
            entity,
            request: Request::RegisterDevice {
                session_token: token.0.clone(),
                device_id: key.id.to_string(),
                kind: "desktop".into(),
                name: match vmux_profile::BUILD_PROFILE {
                    "release" => vmux_profile::Product::name().into(),
                    "local" => format!(
                        "{} ({})",
                        vmux_profile::Product::name(),
                        vmux_profile::GIT_HASH
                    ),
                    "dev" => format!(
                        "{} Dev ({})",
                        vmux_profile::Product::name(),
                        vmux_profile::GIT_HASH
                    ),
                    other => format!("{} ({other})", vmux_profile::Product::name()),
                },
                public_key,
            },
        });
        commands
            .entity(entity)
            .insert(Phase::Registering)
            .remove::<SessionToken>()
            .remove::<Authorization>()
            .remove::<Grant>();
    }
}

fn challenge(
    ready: Populated<(Entity, &Phase, &DeviceKey), (With<Connection>, With<Registered>)>,
    mut send: MessageWriter<SendRequest>,
    mut commands: Commands,
) {
    for (entity, phase, key) in &ready {
        if *phase != Phase::Registering {
            continue;
        }
        commands
            .entity(entity)
            .insert(Phase::Challenging)
            .remove::<Registered>();
        send.write(SendRequest {
            entity,
            request: Request::Challenge {
                device_id: key.id.to_string(),
            },
        });
    }
}

fn verify(
    ready: Populated<(Entity, &Phase, &Challenge, &DeviceKey), With<Connection>>,
    mut send: MessageWriter<SendRequest>,
    mut commands: Commands,
) {
    for (entity, phase, challenge, key) in &ready {
        if *phase != Phase::Challenging {
            continue;
        }
        match ChallengeSignature::try_from((key, challenge.0.as_str())) {
            Ok(signature) => {
                commands
                    .entity(entity)
                    .insert(Phase::Verifying)
                    .remove::<Challenge>();
                send.write(SendRequest {
                    entity,
                    request: Request::Authenticate {
                        signature: signature.0,
                    },
                });
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::from((FailureKind::Storage, error))));
            }
        }
    }
}

fn lookup(
    ready: Populated<(Entity, &Phase), (With<Connection>, With<Verified>)>,
    mut send: MessageWriter<SendRequest>,
    mut commands: Commands,
) {
    for (entity, phase) in &ready {
        if *phase != Phase::Verifying {
            continue;
        }
        commands
            .entity(entity)
            .insert(Phase::LookingUp)
            .remove::<Verified>()
            .remove::<Reusing>();
        send.write(SendRequest {
            entity,
            request: Request::Account,
        });
    }
}

fn bind(
    ready: Populated<
        (
            Entity,
            &ChildOf,
            &Scope,
            &Server,
            &Revision,
            &Phase,
            &RemoteAccount,
        ),
        With<Connection>,
    >,
    accounts: Query<(&vmux_ecs::Uuid, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    mut links: MessageWriter<LinkRequest>,
    mut commands: Commands,
) {
    for (entity, owner, scope, server, generation, phase, account) in &ready {
        if *phase != Phase::LookingUp {
            continue;
        }
        let matches = accounts.iter().any(|(id, parent)| {
            parent.is_some_and(|p| p.parent() == owner.parent())
                && id.0.parse::<Uuid>().ok() == Some(scope.0)
        });
        if account.0.is_nil() || !matches {
            commands
                .entity(entity)
                .insert(Rejected(Failure::from(FailureKind::AccountMismatch)));
            continue;
        }
        let operation_id = Uuid::new_v4();
        links.write(LinkRequest {
            root: owner.parent(),
            operation_id,
            account_id: scope.0,
            binding: Binding {
                server: server.to_string(),
                account_id: Some(account.0.to_string()),
                credential_generation: generation.0,
            },
        });
        commands
            .entity(entity)
            .insert((Phase::Saving, PendingBinding(operation_id)));
    }
}

fn reject(
    rejected: Populated<(Entity, &ChildOf, &Phase, &Rejected, Has<Reusing>), With<Connection>>,
    mut send: MessageWriter<SendRequest>,
    mut commands: Commands,
) {
    for (entity, owner, phase, rejected, reusing) in &rejected {
        if reusing
            && matches!(phase, Phase::Challenging | Phase::Verifying)
            && rejected.0 == Failure::from(FailureKind::NotAuthenticated)
        {
            commands
                .entity(entity)
                .insert(Phase::Authorizing)
                .remove::<Rejected>()
                .remove::<Reusing>();
            send.write(SendRequest {
                entity,
                request: Request::AuthorizeDevice,
            });
        } else {
            commands
                .entity(owner.parent())
                .insert(ConnectionError(rejected.0.clone()));
            commands.entity(entity).despawn();
        }
    }
}
