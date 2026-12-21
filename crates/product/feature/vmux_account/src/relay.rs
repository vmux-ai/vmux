use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::{JobWake, Operation};

use crate::availability::SecureCredentials;
use crate::catalog::Catalog;
use crate::cloud::transport::{LocalCertificate, NativePeer, Reply};
use crate::connection::{
    ChallengeSignature, DeviceKey, OpenRequest, PollReady, PollRequest, Rejected, SendRequest,
    TransportReady,
};
use crate::control::{StoredKeyPrepared, StoredKeyRequest};
use crate::wire::{Request, Response};
use crate::{Account, Binding, Location, Root, Server};

pub struct RelayAssertionPlugin;

impl bevy_app::Plugin for RelayAssertionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                retire, configure, stored, open, handshake, receive, refresh, fail,
            )
                .chain()
                .after(crate::Set::Publish),
        );
    }
}

#[derive(Component, Clone, PartialEq, Eq)]
#[relationship(relationship_target = RelayAssertions)]
pub struct RelayAssertion {
    #[relationship]
    pub account: Entity,
    pub device_id: Uuid,
    pub compact: String,
    pub refresh_at: Option<Instant>,
}

#[derive(Component)]
#[relationship_target(relationship = RelayAssertion)]
pub struct RelayAssertions(Vec<Entity>);

impl RelayAssertion {
    const MIN_REFRESH_SECONDS: u64 = 60;
    const MAX_REFRESH_SECONDS: u64 = 3600;
    const POLL_SLICE_SECONDS: u64 = 60;
    const RETRY_SECONDS: u64 = 30;
}

#[derive(Component, Clone, PartialEq, Eq)]
pub struct RelayAssertionUnavailable(pub crate::Failure);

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
    data: std::path::PathBuf,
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

#[derive(bevy_ecs::system::SystemParam)]
struct Current<'w, 's> {
    catalog: Catalog<'w, 's>,
    roots: ConfiguredRoots<'w, 's>,
    accounts: Query<'w, 's, &'static Binding, With<Account>>,
}

type ConfiguredRoots<'w, 's> = Query<
    'w,
    's,
    (
        &'static Server,
        &'static Location,
        Option<&'static LocalCertificate>,
    ),
    (With<Root>, With<SecureCredentials>),
>;

impl Current<'_, '_> {
    fn context(&self, root: Entity) -> Option<(Context, Server, Option<LocalCertificate>)> {
        let (account, local) = self.catalog.account(root)?;
        let (server, location, certificate) = self.roots.get(root).ok()?;
        let binding = self.accounts.get(account).ok()?;
        if !crate::BindingState::from(binding).valid || binding.server != server.to_string() {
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
            server.clone(),
            certificate.cloned(),
        ))
    }
}

#[allow(clippy::type_complexity)]
fn retire(
    roots: Query<(Entity, Has<RelayAssertion>), With<Root>>,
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
    for (root, has_assertion) in &roots {
        if has_assertion && current.context(root).is_none() {
            commands
                .entity(root)
                .remove::<(RelayAssertion, RelayAssertionUnavailable)>();
        }
    }
    for (entity, owner, context, server, certificate) in &peers {
        let valid =
            current
                .context(owner.parent())
                .is_some_and(|(now, now_server, now_certificate)| {
                    *context == now
                        && *server == now_server
                        && certificate == now_certificate.as_ref()
                });
        if valid {
            continue;
        }
        commands.entity(entity).despawn();
        if let Ok(mut root) = commands.get_entity(owner.parent()) {
            root.remove::<(RelayAssertion, RelayAssertionUnavailable)>();
        }
    }
}

fn configure(
    roots: Query<Entity, (With<Root>, With<SecureCredentials>)>,
    peers: Query<&ChildOf, With<Peer>>,
    current: Current,
    mut requests: MessageWriter<StoredKeyRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for root in &roots {
        if peers.iter().any(|owner| owner.parent() == root) {
            continue;
        }
        let Some((context, server, certificate)) = current.context(root) else {
            continue;
        };
        #[cfg(target_os = "macos")]
        let scope = format!("{}/{}/{}", context.local, server, context.generation);
        #[cfg(target_os = "macos")]
        let data = context.data.clone();
        let entity = commands
            .spawn((
                Operation::bundle("account.relay_assertion").expect("static operation kind"),
                Peer,
                NativePeer,
                Step::Key,
                context,
                server,
                ChildOf(root),
            ))
            .id();
        requests.write(StoredKeyRequest {
            entity,
            #[cfg(target_os = "macos")]
            data,
            #[cfg(target_os = "macos")]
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
    mut peers: Query<(Entity, &Step, &DeviceKey, &mut Reply), With<Peer>>,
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
                            .insert(Rejected(crate::Failure::storage(error)));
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

type AssertionReplies<'w, 's> = Query<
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
    mut peers: AssertionReplies,
    clock: Option<Res<vmux_ecs::time::Clock>>,
    mut polls: MessageWriter<PollRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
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
                    .insert(Rejected(crate::Failure::storage(error)));
                continue;
            }
            _ => {
                commands
                    .entity(entity)
                    .insert(Rejected(crate::Failure::not_authenticated()));
                continue;
            }
        };
        let Some(compact) = assertion.compact() else {
            commands
                .entity(entity)
                .insert(Rejected(crate::Failure::not_authenticated()));
            continue;
        };
        let refresh_seconds = refresh_in_seconds.clamp(
            RelayAssertion::MIN_REFRESH_SECONDS,
            RelayAssertion::MAX_REFRESH_SECONDS,
        );
        let refresh_at = now + Duration::from_secs(refresh_seconds);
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
            seconds: RelayAssertion::POLL_SLICE_SECONDS,
        });
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

type ReadyPeers<'w, 's> =
    Query<'w, 's, (Entity, &'static Step, &'static NextAt), (With<Peer>, With<PollReady>)>;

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
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    for (entity, step, next) in &peers {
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
                .clamp(1, RelayAssertion::POLL_SLICE_SECONDS);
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
    peers: Query<(Entity, &ChildOf, &Rejected), With<Peer>>,
    clock: Option<Res<vmux_ecs::time::Clock>>,
    mut polls: MessageWriter<PollRequest>,
    mut closes: MessageWriter<crate::cloud::transport::CloseRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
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
                NextAt(now + Duration::from_secs(RelayAssertion::RETRY_SECONDS)),
            ));
        closes.write(crate::cloud::transport::CloseRequest { entity });
        polls.write(PollRequest {
            entity,
            seconds: RelayAssertion::RETRY_SECONDS,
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
            .add_message::<crate::cloud::transport::CloseRequest>()
            .insert_resource(JobWake(Waker::from(counter.clone())))
            .add_plugins(RelayAssertionPlugin);
        let server = Server {
            host: "account.vmux.test".into(),
            port: 443,
        };
        let data = PathBuf::from("/tmp/vmux-relay-test");
        let root = app
            .world_mut()
            .spawn((
                Root::at(data.clone(), "default"),
                server.clone(),
                SecureCredentials,
            ))
            .id();
        let local = Uuid::new_v4();
        let remote = Uuid::new_v4();
        let account = app
            .world_mut()
            .spawn((
                Account::bundle(local),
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

    #[test]
    fn relay_assertion_links_to_account_and_clears_on_account_despawn() {
        let mut app = App::new();
        app.add_message::<StoredKeyRequest>()
            .add_message::<OpenRequest>()
            .add_message::<SendRequest>()
            .add_message::<PollRequest>()
            .add_message::<crate::cloud::transport::CloseRequest>()
            .add_plugins(RelayAssertionPlugin);
        let server = Server {
            host: "account.vmux.test".into(),
            port: 443,
        };
        let data = PathBuf::from("/tmp/vmux-relay-rel-test");
        let root = app
            .world_mut()
            .spawn((
                Root::at(data.clone(), "default"),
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
                Account::bundle(local),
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
        assert_eq!(linked.0, vec![root]);

        app.world_mut().despawn(account);
        assert!(app.world().get::<RelayAssertion>(root).is_none());
    }
}
