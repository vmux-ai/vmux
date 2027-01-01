use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::time::Clock;
use vmux_ecs::{JobWake, OperationBundle, Uuid as Id};

use crate::availability::SecureCredentials;
use crate::cloud::transport::{CloseRequest, LocalCertificate, NativePeer, Reply};
use crate::connection::{
    ChallengeSignature, DeviceKey, OpenRequest, PollReady, PollRequest, Rejected, SendRequest,
    TransportReady,
};
use crate::control::{StoredKeyPrepared, StoredKeyRequest};
use crate::wire::{Request, Response};
use crate::{Account, Binding, BindingState, Failure, FailureKind, Location, Root, Server};
pub use vmux_contract::account::{RelayAssertion, RelayAssertionUnavailable, RelayAssertions};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RelayStage {
    Connect,
    Exchange,
}

pub struct RelayTokenPlugin;

impl bevy_app::Plugin for RelayTokenPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (RelayStage::Connect, RelayStage::Exchange)
                .chain()
                .after(crate::Set::Publish),
        )
        .add_systems(
            Update,
            (
                retire.run_if(
                    any_with_component::<RelayAssertion>.or_else(any_with_component::<Peer>),
                ),
                configure,
                stored,
                open,
            )
                .chain()
                .in_set(RelayStage::Connect),
        )
        .add_systems(
            Update,
            (handshake, receive, refresh, fail)
                .chain()
                .in_set(RelayStage::Exchange),
        );
    }
}

const MIN_REFRESH_SECONDS: u64 = 60;
const MAX_REFRESH_SECONDS: u64 = 3600;
const POLL_SLICE_SECONDS: u64 = 60;
const RETRY_SECONDS: u64 = 30;

#[derive(Component)]
#[require(Step = Step::Key)]
struct Peer;

#[derive(Component, PartialEq, Eq)]
#[component(immutable)]
struct Context {
    account: Entity,
    local: Uuid,
    remote: Uuid,
    generation: u64,
    data: PathBuf,
}

#[derive(Component)]
enum Step {
    Key,
    Open,
    Challenge,
    Prove,
    Assert,
    Wait,
    Retry,
}

#[derive(Component)]
struct ProvenDevice(Uuid);

#[derive(Component)]
struct NextAt(Instant);

fn retire(
    roots: Query<
        (
            Entity,
            Has<RelayAssertion>,
            Option<(&Server, &Location, Option<&LocalCertificate>)>,
            Has<SecureCredentials>,
        ),
        With<Root>,
    >,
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
    accounts: Query<(Entity, &Id, &Binding, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    mut commands: Commands,
) {
    for (root, has_assertion, config, secure) in &roots {
        if !has_assertion {
            continue;
        }
        let valid = secure
            && config.is_some_and(|(server, _, _)| {
                accounts.iter().any(|(_, id, binding, parent)| {
                    let valid = BindingState::from(binding).valid
                        && binding.server == server.to_string()
                        && binding
                            .account_id
                            .as_deref()
                            .is_some_and(|s| Uuid::parse_str(s).is_ok());
                    parent.is_some_and(|p| p.parent() == root)
                        && id.0.parse::<Uuid>().is_ok()
                        && valid
                })
            });
        if !valid {
            commands
                .entity(root)
                .remove::<(RelayAssertion, RelayAssertionUnavailable)>();
        }
    }
    for (entity, owner, context, server, certificate) in &peers {
        let root = owner.parent();
        let valid = roots
            .get(root)
            .ok()
            .filter(|(_, _, _, secure)| *secure)
            .and_then(|(_, _, config, _)| config)
            .and_then(|(now_server, location, now_cert)| {
                let (account, id, binding, _) = accounts
                    .iter()
                    .find(|(_, _, _, parent)| parent.is_some_and(|p| p.parent() == root))?;
                let local = id.0.parse().ok()?;
                if !BindingState::from(binding).valid || binding.server != now_server.to_string() {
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
        if let Ok(mut root) = commands.get_entity(root) {
            root.remove::<(RelayAssertion, RelayAssertionUnavailable)>();
        }
    }
}

fn configure(
    roots: Populated<
        (Entity, &Server, &Location, Option<&LocalCertificate>),
        (With<Root>, With<SecureCredentials>),
    >,
    peers: Query<&ChildOf, With<Peer>>,
    accounts: Query<(Entity, &Id, &Binding, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    mut requests: MessageWriter<StoredKeyRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (root, server, location, certificate) in &roots {
        if peers.iter().any(|owner| owner.parent() == root) {
            continue;
        }
        let Some((account, id, binding, _)) = accounts
            .iter()
            .find(|(_, _, _, parent)| parent.is_some_and(|p| p.parent() == root))
        else {
            continue;
        };
        let Ok(local) = id.0.parse() else { continue };
        let Some(remote) = (BindingState::from(binding).valid
            && binding.server == server.to_string())
        .then_some(binding.account_id.as_deref())
        .flatten()
        .and_then(|s| Uuid::parse_str(s).ok()) else {
            continue;
        };
        let scope = format!("{local}/{server}/{}", binding.credential_generation);
        let data = location.0.clone();
        let mut peer = commands.spawn((
            OperationBundle::named("account.relay_assertion"),
            Peer,
            NativePeer,
            Step::Key,
            Context {
                account,
                local,
                remote,
                generation: binding.credential_generation,
                data: data.clone(),
            },
            server.clone(),
            ChildOf(root),
        ));
        if let Some(certificate) = certificate {
            peer.insert(certificate.clone());
        }
        let entity = peer.id();
        requests.write(StoredKeyRequest {
            entity,
            data,
            scope,
        });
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
                    .insert(Rejected(Failure::from(FailureKind::NotAuthenticated)));
                continue;
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::from((FailureKind::Storage, error))));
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
    mut peers: Populated<(Entity, &Step, &DeviceKey, &mut Reply), With<Peer>>,
    mut requests: MessageWriter<SendRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, step, key, mut reply) in &mut peers {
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
                            .insert(Rejected(Failure::from((FailureKind::Storage, error))));
                    }
                }
            }
            (Step::Prove, Ok(Response::Authenticated)) => {
                requests.write(SendRequest {
                    entity,
                    request: Request::Assertion,
                });
                commands
                    .entity(entity)
                    .insert((Step::Assert, ProvenDevice(key.id)))
                    .remove::<DeviceKey>();
            }
            (_, Err(error)) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::from((FailureKind::Storage, error))));
            }
            _ => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::from(FailureKind::NotAuthenticated)));
            }
        }
        commands.entity(entity).remove::<Reply>();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn receive(
    mut peers: Populated<
        (Entity, &ChildOf, &Context, &Step, &ProvenDevice, &mut Reply),
        With<Peer>,
    >,
    clock: Option<Res<Clock>>,
    mut polls: MessageWriter<PollRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
    for (entity, owner, context, step, device, mut reply) in &mut peers {
        if !matches!(step, Step::Assert) {
            continue;
        }
        let Some(response) = reply.0.take() else {
            continue;
        };
        let (assertion, refresh_in_seconds) = match response {
            Ok(Response::Asserted {
                assertion,
                refresh_in_seconds,
            }) => (assertion, refresh_in_seconds),
            Err(error) => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::from((FailureKind::Storage, error))));
                continue;
            }
            _ => {
                commands
                    .entity(entity)
                    .insert(Rejected(Failure::from(FailureKind::NotAuthenticated)));
                continue;
            }
        };
        let Some(compact) = Option::<String>::from(&assertion) else {
            commands
                .entity(entity)
                .insert(Rejected(Failure::from(FailureKind::NotAuthenticated)));
            continue;
        };
        let refresh_at = now
            + Duration::from_secs(
                refresh_in_seconds.clamp(MIN_REFRESH_SECONDS, MAX_REFRESH_SECONDS),
            );
        commands
            .entity(owner.parent())
            .insert(RelayAssertion {
                account: context.account,
                device_id: device.0,
                compact,
                refresh_at: Some(refresh_at),
            })
            .remove::<RelayAssertionUnavailable>();
        commands
            .entity(entity)
            .insert((Step::Wait, NextAt(refresh_at)))
            .remove::<Reply>();
        polls.write(PollRequest {
            entity,
            seconds: POLL_SLICE_SECONDS,
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn refresh(
    peers: Populated<(Entity, &Step, &NextAt), (With<Peer>, With<PollReady>)>,
    clock: Option<Res<Clock>>,
    mut requests: MessageWriter<SendRequest>,
    mut polls: MessageWriter<PollRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
    for (entity, step, next) in &peers {
        if !matches!(step, Step::Retry | Step::Wait) {
            continue;
        }
        commands.entity(entity).remove::<PollReady>();
        let rem = next.0.saturating_duration_since(now);
        let secs = rem
            .as_secs()
            .saturating_add(u64::from(rem.subsec_nanos() > 0));
        if matches!(step, Step::Retry) {
            if now >= next.0 {
                commands.entity(entity).despawn();
            } else {
                polls.write(PollRequest {
                    entity,
                    seconds: secs.max(1),
                });
            }
        } else if now < next.0 {
            let seconds = secs.clamp(1, POLL_SLICE_SECONDS);
            polls.write(PollRequest { entity, seconds });
        } else {
            requests.write(SendRequest {
                entity,
                request: Request::Assertion,
            });
            commands.entity(entity).insert(Step::Assert);
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn fail(
    peers: Populated<(Entity, &ChildOf, &Rejected), With<Peer>>,
    clock: Option<Res<Clock>>,
    mut polls: MessageWriter<PollRequest>,
    mut closes: MessageWriter<CloseRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
    for (entity, owner, rejected) in &peers {
        commands
            .entity(owner.parent())
            .remove::<RelayAssertion>()
            .insert(RelayAssertionUnavailable(rejected.0.clone()));
        commands
            .entity(entity)
            .remove::<(Rejected, Reply, PollReady)>()
            .insert((
                Step::Retry,
                NextAt(now + Duration::from_secs(RETRY_SECONDS)),
            ));
        closes.write(CloseRequest { entity });
        polls.write(PollRequest {
            entity,
            seconds: RETRY_SECONDS,
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Wake, Waker};

    use bevy_ecs::message::Messages;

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
    fn retry_reschedules_remaining_delay_on_early_poll_ready_without_spinning() {
        let counter = Arc::new(CountWake(AtomicUsize::new(0)));
        let mut app = App::new();
        app.add_message::<StoredKeyRequest>()
            .add_message::<OpenRequest>()
            .add_message::<SendRequest>()
            .add_message::<PollRequest>()
            .add_message::<CloseRequest>()
            .insert_resource(JobWake(Waker::from(counter.clone())))
            .add_plugins(RelayTokenPlugin);
        let server = Server {
            host: "account.vmux.test".into(),
            port: 443,
        };
        let data = PathBuf::from("/tmp/vmux-relay-test");
        let root = app
            .world_mut()
            .spawn((
                crate::RootBundle::from((data.clone(), "default")),
                server.clone(),
                SecureCredentials,
            ))
            .id();
        let local = Uuid::new_v4();
        let remote = Uuid::new_v4();
        let account = app
            .world_mut()
            .spawn((
                crate::profile::AccountBundle::from(local),
                Binding {
                    server: server.to_string(),
                    account_id: Some(remote.to_string()),
                    credential_generation: 1,
                },
                ChildOf(root),
            ))
            .id();
        let peer = app
            .world_mut()
            .spawn((
                Peer,
                ChildOf(root),
                Context {
                    account,
                    local,
                    remote,
                    generation: 1,
                    data,
                },
                server,
                Step::Assert,
                Rejected(Failure::from((FailureKind::Storage, "boom".into()))),
                PollReady,
            ))
            .id();

        app.update();
        assert!(matches!(app.world().get::<Step>(peer), Some(Step::Retry)));
        assert!(app.world().get::<PollReady>(peer).is_none());

        app.world_mut()
            .resource_mut::<Messages<PollRequest>>()
            .clear();
        counter.0.store(0, Ordering::SeqCst);
        app.world_mut()
            .entity_mut(peer)
            .insert((NextAt(Instant::now() + Duration::from_secs(10)), PollReady));
        app.update();
        let scheduled: Vec<(Entity, u64)> = app
            .world()
            .resource::<Messages<PollRequest>>()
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

    #[test]
    fn relay_assertion_links_to_account_and_clears_on_account_despawn() {
        let mut app = App::new();
        app.add_message::<StoredKeyRequest>()
            .add_message::<OpenRequest>()
            .add_message::<SendRequest>()
            .add_message::<PollRequest>()
            .add_message::<CloseRequest>()
            .add_plugins(RelayTokenPlugin);
        let server = Server {
            host: "account.vmux.test".into(),
            port: 443,
        };
        let data = PathBuf::from("/tmp/vmux-relay-rel-test");
        let root = app
            .world_mut()
            .spawn((
                crate::RootBundle::from((data.clone(), "default")),
                server.clone(),
                SecureCredentials,
            ))
            .id();
        let local = Uuid::new_v4();
        let remote = Uuid::new_v4();
        let device_id = Uuid::new_v4();
        let account = app
            .world_mut()
            .spawn((
                crate::profile::AccountBundle::from(local),
                Binding {
                    server: server.to_string(),
                    account_id: Some(remote.to_string()),
                    credential_generation: 1,
                },
                ChildOf(root),
            ))
            .id();
        app.world_mut().spawn((
            Peer,
            ChildOf(root),
            Context {
                account,
                local,
                remote,
                generation: 1,
                data,
            },
            server,
            Step::Assert,
            ProvenDevice(device_id),
            Reply(Some(Ok(Response::Asserted {
                assertion: crate::wire::WireAssertion {
                    claims: "deadbeef".into(),
                    signature: "cafebabe".into(),
                },
                refresh_in_seconds: 120,
            }))),
        ));

        app.update();
        let assertion = app.world().get::<RelayAssertion>(root).unwrap();
        assert_eq!(assertion.account, account);
        assert_eq!(assertion.device_id, device_id);
        assert_eq!(assertion.compact, "a1.deadbeef.cafebabe");
        let linked = app.world().get::<RelayAssertions>(account).unwrap();
        assert_eq!(linked.iter().collect::<Vec<_>>(), vec![root]);

        app.world_mut().despawn(account);
        assert!(app.world().get::<RelayAssertion>(root).is_none());
    }
}
