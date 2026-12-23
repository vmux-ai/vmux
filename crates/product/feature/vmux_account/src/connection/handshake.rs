use std::time::Instant;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::record::Scope;
use vmux_ecs::{EntityTarget, Revision};

use super::{
    Authorization, Authorized, Challenge, ChallengeSignature, Connection, ConnectionError,
    DeviceKey, Flow, Grant, KeyPrepared, KeyRequest, PendingBinding, Phase, PollReady, PollRequest,
    PublicKeyHex, Registered, Rejected, RemoteAccount, SendRequest, Server, SessionToken, Slowed,
    TransportReady, Verified, Waiting,
};
use crate::catalog::Catalog;
use crate::wire::Request;
use crate::{Account, Binding, Failure, LinkRequest, Location};

pub(super) struct HandshakePlugin;

impl bevy_app::Plugin for HandshakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                guard,
                key.run_if(any_with_component::<TransportReady>),
                prepare.run_if(any_with_component::<KeyPrepared>),
                authorize.run_if(any_with_component::<Authorized>),
                poll.run_if(any_with_component::<Grant>),
                register.run_if(any_with_component::<SessionToken>),
                challenge.run_if(any_with_component::<Registered>),
                verify.run_if(any_with_component::<Challenge>),
                lookup.run_if(any_with_component::<Verified>),
                bind.run_if(any_with_component::<RemoteAccount>),
                reject.run_if(any_with_component::<Rejected>),
            )
                .chain()
                .in_set(Flow::Progress)
                .run_if(any_with_component::<Connection>),
        );
    }
}

#[derive(Component)]
struct Reusing;

#[derive(Component)]
struct PreparingKey;

fn guard(
    connections: Sessions,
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

fn key(connected: KeyInputs, mut requests: MessageWriter<KeyRequest>, mut commands: Commands) {
    for (entity, scope, server, generation, location) in &connected {
        requests.write(KeyRequest {
            entity,
            data: location.0.clone(),
            scope: format!("{}/{}/{}", scope.0, server, generation.0),
        });
        commands.entity(entity).insert(PreparingKey);
    }
}

fn prepare(mut ready: PreparedKeys, mut send: MessageWriter<SendRequest>, mut commands: Commands) {
    for (entity, mut prepared) in &mut ready {
        let Some(result) = prepared.0.take() else {
            continue;
        };
        let key = match result {
            Ok(key) => key,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::storage(error)));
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
    ready: Query<(Entity, &Phase, &Grant, &Authorization, &Server), With<Authorized>>,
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
                    .parse::<std::net::IpAddr>()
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
                .insert(Rejected(Failure::invalid_store()));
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
    mut pending: PendingPoll,
    clock: Option<Res<vmux_ecs::time::Clock>>,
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
                .insert(Rejected(Failure::authorization_expired()));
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
    ready: Query<(Entity, &Phase, &SessionToken, &DeviceKey)>,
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
                    .insert(Rejected(Failure::storage(error)));
                continue;
            }
        };
        send.write(SendRequest {
            entity,
            request: Request::RegisterDevice {
                session_token: token.0.clone(),
                device_id: key.id.to_string(),
                kind: "desktop".into(),
                name: vmux_profile::Product::display_name(),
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
    ready: Query<(Entity, &Phase, &DeviceKey), With<Registered>>,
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
    ready: Query<(Entity, &Phase, &Challenge, &DeviceKey)>,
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
                    .insert(Rejected(Failure::storage(error)));
            }
        }
    }
}

fn lookup(
    ready: Query<(Entity, &Phase), With<Verified>>,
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
    ready: Accounts,
    catalog: Catalog,
    mut links: MessageWriter<LinkRequest>,
    mut commands: Commands,
) {
    for (entity, owner, scope, server, generation, phase, account) in &ready {
        if *phase != Phase::LookingUp {
            continue;
        }
        if account.0.is_nil()
            || catalog
                .account(owner.parent())
                .is_none_or(|(_, id)| id != scope.0)
        {
            commands
                .entity(entity)
                .insert(Rejected(Failure::account_mismatch()));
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

fn reject(rejected: Rejections, mut send: MessageWriter<SendRequest>, mut commands: Commands) {
    for (entity, owner, phase, rejected, reusing) in &rejected {
        if reusing
            && matches!(phase, Phase::Challenging | Phase::Verifying)
            && rejected.0 == Failure::not_authenticated()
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

type KeyInputs<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Scope,
        &'static Server,
        &'static Revision,
        &'static Location,
    ),
    (
        With<Connection>,
        With<TransportReady>,
        Without<PreparingKey>,
    ),
>;

type Sessions<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static EntityTarget<Account>,
        &'static Scope,
        &'static Phase,
        &'static Server,
        &'static Revision,
        Option<&'static RemoteAccount>,
    ),
    With<Connection>,
>;

type PreparedKeys<'w, 's> =
    Query<'w, 's, (Entity, &'static mut KeyPrepared), (With<Connection>, With<TransportReady>)>;

type PendingPoll<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Phase,
        &'static mut Grant,
        Has<Waiting>,
        Has<Slowed>,
        Has<PollReady>,
    ),
>;

type Accounts<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Scope,
        &'static Server,
        &'static Revision,
        &'static Phase,
        &'static RemoteAccount,
    ),
>;

type Rejections<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Phase,
        &'static Rejected,
        Has<Reusing>,
    ),
    With<Connection>,
>;
