use super::*;
#[cfg(feature = "profile-sync")]
use crate::cloud::transport::{Reply, TransportPlugin};
#[cfg(feature = "profile-sync")]
use crate::connection::DeviceKey;
use crate::connection::{
    Authorization, Authorized, Challenge, Grant, KeyMaterial, KeyPrepared, KeyRequest, OpenRequest,
    PollReady, PollRequest, Registered, RemoteAccount, SendRequest, SessionToken, TransportReady,
    Verified, Waiting,
};
use crate::wire::Request;
use crate::{
    Binding, CancelConnectRequest, ConnectRequest, Connection, DisconnectRequest, Disconnecting,
    LinkRequest, Phase, Server, SyncEnabled, SyncRequest,
};
use crate::{
    CreateRequest, Error, Failure, FailureKind, MutationCompleted, RenameRequest, RootBundle,
};
use crate::{Owner, Profile};
#[cfg(feature = "profile-sync")]
use bevy_ecs::system::RunSystemOnce;
#[cfg(feature = "profile-sync")]
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
#[cfg(feature = "profile-sync")]
use std::env;
#[cfg(feature = "profile-sync")]
use std::io::{Read, Write};
use std::mem;
#[cfg(feature = "profile-sync")]
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
#[cfg(feature = "profile-sync")]
use std::thread;
use std::time::{Duration, Instant};
#[cfg(feature = "profile-sync")]
use url::form_urlencoded;
use uuid::Uuid;
use vmux_contract::ProfileId;
#[cfg(feature = "profile-sync")]
use vmux_contract::account::ProfileSyncActivity;
#[cfg(feature = "profile-sync")]
use vmux_ecs::record::Record;
use vmux_ecs::{Ready, Revision, Uuid as Id};
#[cfg(feature = "profile-sync")]
use vmux_flag::flag;
#[cfg(feature = "profile-sync")]
use vmux_flag::snapshot::Document;
use vmux_test::{Driver, TempDir, TestCorePlugins};

mod lifecycle;
mod sync;

struct Fixture {
    app: App,
    root: Entity,
}

impl Fixture {
    fn account(&self) -> (Entity, Uuid, u64) {
        for entity in self.app.world().get::<Children>(self.root).unwrap().iter() {
            if self.app.world().get::<crate::Account>(entity).is_some() {
                return (
                    entity,
                    self.app
                        .world()
                        .get::<Id>(entity)
                        .unwrap()
                        .0
                        .parse()
                        .unwrap(),
                    self.app.world().get::<Revision>(entity).unwrap().0,
                );
            }
        }
        panic!("account is missing")
    }

    fn connection(&self) -> Option<Entity> {
        self.app
            .world()
            .get::<Children>(self.root)?
            .iter()
            .find(|&entity| self.app.world().get::<Connection>(entity).is_some())
    }

    fn phase(&mut self, expected: Phase) -> Entity {
        let root = self.root;
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(12), |world| {
                if let Some(error) = world.get::<crate::ConnectionError>(root) {
                    panic!("connection failed: {:?}", error.0);
                }
                world
                    .get::<Children>(root)
                    .and_then(|children| {
                        children
                            .iter()
                            .find(|&entity| world.get::<Connection>(entity).is_some())
                    })
                    .is_some_and(|entity| world.get::<Phase>(entity) == Some(&expected))
            })
            .unwrap_or_else(|_| {
                panic!(
                    "connection timed out waiting for {:?}; current: {:?}",
                    mem::discriminant(&expected),
                    self.connection()
                        .and_then(|entity| self.app.world().get::<Phase>(entity))
                        .map(mem::discriminant)
                )
            });
        self.connection().unwrap()
    }

    fn gateway(&mut self, account: Uuid, approved: bool) {
        self.app.add_plugins(GatewayPlugin);
        self.app.world_mut().entity_mut(self.root).insert((
            crate::CloudAvailable,
            Server {
                host: "accounts.example".into(),
                port: 8788,
            },
        ));
        let mut gateway =
            self.app
                .world_mut()
                .spawn((Gateway, Id(account.to_string()), ChildOf(self.root)));
        if approved {
            gateway.insert(Approved);
        }
    }

    fn connect(&mut self) {
        let account_id = self.account().1;
        self.app.world_mut().write_message(ConnectRequest {
            root: self.root,
            account_id,
        });
    }

    fn select(&mut self, profile_id: Uuid, enabled: bool) -> MutationCompleted {
        let (_, account_id, binding_revision) = self.account();
        let operation_id = Uuid::new_v4();
        self.app.world_mut().write_message(SyncRequest {
            root: self.root,
            operation_id,
            account_id,
            binding_revision,
            profile_id,
            enabled,
        });
        self.result(operation_id)
    }
    fn at(data: &Path) -> Self {
        let mut app = App::new();
        app.add_plugins((
            TestCorePlugins,
            vmux_job::JobsPlugin,
            AccountPlugin {
                local: true,
                ..AccountPlugin::core()
            },
        ));
        let root = app
            .world_mut()
            .spawn(RootBundle::from((data, "personal")))
            .id();
        let mut fixture = Self { app, root };
        fixture.ready();
        fixture
    }

    #[cfg(feature = "profile-sync")]
    fn transfer(&mut self) {
        self.app.add_plugins((
            vmux_flag::RuntimePlugin,
            crate::sync_runtime::ProfileSyncPlugin,
        ));
        let provider = self
            .app
            .world_mut()
            .spawn((
                vmux_flag::ProviderBundle::new("development"),
                vmux_flag::ReleaseProvider,
            ))
            .id();
        self.app.world_mut().spawn((
            Name::new("Installation flags"),
            vmux_flag::InstallationScope,
            flag::Context::installation("device-a"),
        ));
        self.app.world_mut().write_message(vmux_flag::Tick(1000));
        let document = Document::try_from(
            br#"{"schema_version":1,"environment":"development","revision":1,"issued_at":1000,"valid_until":2000,"flags":{"profile.sync":true}}"#.as_slice(),
        )
        .unwrap();
        self.app.world_mut().write_message(vmux_flag::Receive {
            receipt: None,
            provider,
            generation: 0,
            document,
            source: flag::Source::Cloud,
        });
        self.app.update();
    }

    #[cfg(feature = "profile-sync")]
    fn flag(&mut self, revision: u64, enabled: bool) {
        let world = self.app.world_mut();
        let provider = world
            .query_filtered::<Entity, With<vmux_flag::Provider>>()
            .single(world)
            .unwrap();
        let bytes = serde_json::to_vec(&serde_json::json!({
            "schema_version": 1,
            "environment": "development",
            "revision": revision,
            "issued_at": 1000,
            "valid_until": 2000,
            "flags": {"profile.sync": enabled}
        }))
        .unwrap();
        world.write_message(vmux_flag::Receive {
            receipt: None,
            provider,
            generation: 0,
            document: Document::try_from(bytes.as_slice()).unwrap(),
            source: flag::Source::Cloud,
        });
        self.app.update();
    }

    #[cfg(feature = "profile-sync")]
    fn upload(&mut self) -> crate::sync::UploadRequest {
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(8), |world| {
                !world
                    .resource::<Messages<crate::sync::UploadRequest>>()
                    .is_empty()
            })
            .expect("selected Profile was not dispatched");
        Driver(&mut self.app)
            .drain_messages::<crate::sync::UploadRequest>()
            .into_iter()
            .next()
            .unwrap()
    }

    #[cfg(feature = "profile-sync")]
    fn listed(&mut self, records: Vec<Record>) {
        self.page(records, None);
    }

    #[cfg(feature = "profile-sync")]
    fn page(&mut self, records: Vec<Record>, next: Option<Uuid>) {
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(8), |world| {
                !world
                    .resource::<Messages<crate::sync::ListRequest>>()
                    .is_empty()
            })
            .expect("remote Profile enumeration did not start");
        let request = Driver(&mut self.app)
            .drain_messages::<crate::sync::ListRequest>()
            .into_iter()
            .next()
            .unwrap();
        self.app
            .world_mut()
            .entity_mut(request.entity)
            .insert(Reply(Some(Ok(crate::wire::Response::Entities {
                entities: records,
                next,
            }))));
        self.app.update();
    }

    #[cfg(feature = "profile-sync")]
    fn native(&mut self) {
        let port = env::var("VMUX_LOCAL_CLOUD_TEST_ACCOUNT_PORT")
            .expect("local Account test port")
            .parse()
            .unwrap();
        env::var("VMUX_LOCAL_QUIC_FINGERPRINT").expect("exact local certificate fingerprint");
        let mut seed = [0; 32];
        SystemRandom::new().fill(&mut seed).unwrap();
        self.app.add_plugins((TransportPlugin, GatewayPlugin));
        self.app.world_mut().entity_mut(self.root).insert((
            crate::CloudAvailable,
            Server {
                host: "localhost".into(),
                port,
            },
        ));
        self.app.world_mut().spawn((
            NativeIdentity,
            ChildOf(self.root),
            DeviceKey {
                id: Uuid::new_v4(),
                seed: zeroize::Zeroizing::new(seed),
            },
        ));
        self.connect();
        let connection = self.phase(Phase::AwaitingApproval);
        let code = self
            .app
            .world()
            .get::<crate::Authorization>(connection)
            .unwrap()
            .user_code
            .clone();
        let port = env::var("VMUX_LOCAL_CLOUD_TEST_HTTP_PORT")
            .expect("local approval test port")
            .parse()
            .unwrap();
        let form = NativeHttp::request(port, "GET", "/development/devices", "");
        let token = form
            .split("name=\"token\" value=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let body = form_urlencoded::Serializer::new(String::new())
            .append_pair("user_code", &code)
            .append_pair("token", token)
            .finish();
        NativeHttp::request(port, "POST", "/development/devices/approve", &body);
        self.phase(Phase::Connected);
    }

    #[cfg(feature = "profile-sync")]
    fn synced(&mut self, profile: Uuid, remote_revision: u64) {
        let target = profile.to_string();
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(12), |world| {
                world.iter_entities().any(|entity| {
                    entity.contains::<Profile>()
                        && !entity.contains::<crate::mutations::Proposal>()
                        && entity.get::<Id>().is_some_and(|id| id.0 == target)
                        && entity
                            .get::<crate::RemoteRevision>()
                            .is_some_and(|remote| remote.0 == remote_revision)
                        && entity
                            .get::<Revision>()
                            .zip(entity.get::<crate::SyncedRevision>())
                            .is_some_and(|(local, synced)| synced.0 == local.0)
                })
            })
            .expect("native Profile synchronization did not commit");
    }

    #[cfg(feature = "profile-sync")]
    fn remote(&mut self, profile: Uuid, revision: u64) {
        let target = profile.to_string();
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(12), |world| {
                world.iter_entities().any(|entity| {
                    entity.contains::<crate::RemoteProfile>()
                        && entity.get::<Id>().is_some_and(|id| id.0 == target)
                        && entity
                            .get::<Revision>()
                            .is_some_and(|current| current.0 == revision)
                })
            })
            .expect("native remote Profile enumeration did not complete");
    }

    #[cfg(feature = "profile-sync")]
    fn conflict(&mut self, profile: Uuid) -> Uuid {
        let account = self.account().0;
        let target = profile.to_string();
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            self.app.update();
            let current = self
                .app
                .world_mut()
                .query_filtered::<(&Id, &Owner, &ProfileSyncActivity), With<Profile>>()
                .iter(self.app.world())
                .find(|(id, owner, _)| owner.0 == account && id.0 == target)
                .and_then(|(_, _, activity)| {
                    if activity.active {
                        return None;
                    }
                    activity.conflict.as_ref().map(|conflict| conflict.id)
                });
            if let Some(current) = current {
                return current;
            }
            assert!(Instant::now() < deadline, "Profile conflict did not settle");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[cfg(feature = "profile-sync")]
    fn received(&self, id: Uuid, revision: u64, name: Option<&str>) -> Record {
        let account = self
            .app
            .world()
            .get::<Binding>(self.account().0)
            .unwrap()
            .account_id
            .as_ref()
            .unwrap()
            .clone();
        let mut components = vec![serde_json::json!({"key":"profile","version":1,"value":null})];
        if let Some(name) = name {
            components.push(serde_json::json!({"key":"name","version":1,"value":name}));
        }
        serde_json::from_value(serde_json::json!({"id":id,"scope_id":account,"revision":revision,"components":components,"relationships":[{"key":"account","version":1,"target":account,"position":0,"owned":true}],"deleted":name.is_none()})).unwrap()
    }

    #[cfg(feature = "profile-sync")]
    fn imported(&mut self, id: Uuid, name: &str) -> (Entity, String) {
        let target = id.to_string();
        let mut found = None;
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(8), |world| {
                found = world.iter_entities().find_map(|entity| {
                    if !entity.contains::<Profile>()
                        || entity.contains::<crate::mutations::Proposal>()
                    {
                        return None;
                    }
                    let current = entity.get::<Id>()?;
                    let current_name = entity.get::<Name>()?;
                    let directory = entity.get::<ProfileId>()?;
                    (current.0 == target && current_name.as_str() == name)
                        .then(|| (entity.id(), directory.0.clone()))
                });
                found.is_some()
            })
            .expect("remote Profile name was not committed");
        found.unwrap()
    }

    fn ready(&mut self) {
        let root = self.root;
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(5), |world| {
                if let Some(error) = world.get::<Error>(root) {
                    panic!("account load failed: {:?}", error.0);
                }
                world.get::<Ready>(root).is_some()
            })
            .expect("account load timed out");
    }

    fn profile(&mut self, directory_id: &str) -> (Uuid, String, Uuid, u64) {
        let mut rows = self
            .app
            .world_mut()
            .query_filtered::<(&Id, &ProfileId, &Name, &Owner, &Revision), With<Profile>>();
        let (_, id, name, owner, revision) = {
            let row = rows
                .iter(self.app.world())
                .find(|(_, directory, _, _, _)| directory.0 == directory_id)
                .expect("profile exists");
            (
                row.1.0.clone(),
                row.0.0.parse().unwrap(),
                row.2.as_str().to_string(),
                row.3.0,
                row.4.0,
            )
        };
        let account = self
            .app
            .world()
            .get::<Id>(owner)
            .unwrap()
            .0
            .parse()
            .unwrap();
        (id, name, account, revision)
    }

    fn entity(&mut self, directory_id: &str) -> Entity {
        let mut profiles = self
            .app
            .world_mut()
            .query_filtered::<(Entity, &ProfileId), With<Profile>>();
        for (entity, id) in profiles.iter(self.app.world()) {
            if id.0 == directory_id {
                return entity;
            }
        }
        panic!("profile does not exist: {directory_id}")
    }

    fn create(&mut self, id: Uuid, name: &str) -> MutationCompleted {
        self.app.world_mut().write_message(CreateRequest {
            root: self.root,
            operation_id: id,
            name: name.into(),
        });
        self.result(id)
    }

    fn rename(&mut self, id: Uuid, profile_id: Uuid, name: &str) -> MutationCompleted {
        self.app.world_mut().write_message(RenameRequest {
            root: self.root,
            operation_id: id,
            profile_id,
            name: name.into(),
        });
        self.result(id)
    }

    fn result(&mut self, id: Uuid) -> MutationCompleted {
        Driver(&mut self.app)
            .drive_until(Duration::from_secs(5), |world| {
                let messages = world.resource::<Messages<MutationCompleted>>();
                messages
                    .get_cursor()
                    .read(messages)
                    .any(|result| result.operation_id == id)
            })
            .expect("profile mutation timed out");
        Driver(&mut self.app)
            .drain_messages::<MutationCompleted>()
            .into_iter()
            .find(|result| result.operation_id == id)
            .unwrap()
    }
}

#[cfg(feature = "profile-sync")]
#[derive(Component)]
struct NativeIdentity;

#[cfg(feature = "profile-sync")]
struct NativeHttp;

#[cfg(feature = "profile-sync")]
impl NativeHttp {
    fn request(port: u16, method: &str, path: &str, body: &str) -> String {
        let mut stream = TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], port)),
            Duration::from_secs(5),
        )
        .unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: localhost:{port}\r\nOrigin: http://localhost:{port}\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        let mut output = String::new();
        stream.take(32 * 1024).read_to_string(&mut output).unwrap();
        assert!(
            output.starts_with("HTTP/1.1 200"),
            "local HTTP operation failed: {output}"
        );
        output
    }
}

struct GatewayPlugin;

impl bevy_app::Plugin for GatewayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (open, key, respond, delay).in_set(Set::Dispatch));
    }
}

#[derive(Component)]
struct Gateway;

#[derive(Component)]
struct Approved;

fn open(
    mut requests: MessageReader<OpenRequest>,
    active: Query<&ChildOf, With<Connection>>,
    gateways: Query<&ChildOf, With<Gateway>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        assert!(!request.server.host.is_empty());
        if active.get(request.entity).is_ok_and(|parent| {
            gateways
                .iter()
                .any(|gateway| gateway.parent() == parent.parent())
        }) {
            commands.entity(request.entity).insert(TransportReady);
        }
    }
}

fn key(
    mut requests: MessageReader<KeyRequest>,
    active: Query<(), With<Connection>>,
    #[cfg(feature = "profile-sync")] connections: Query<&ChildOf, With<Connection>>,
    #[cfg(feature = "profile-sync")] identities: Query<
        (&ChildOf, &DeviceKey),
        With<NativeIdentity>,
    >,
    mut commands: Commands,
) {
    for request in requests.read() {
        assert!(!request.data.as_os_str().is_empty());
        assert!(!request.scope.is_empty());
        #[cfg(feature = "profile-sync")]
        if let Ok(parent) = connections.get(request.entity)
            && let Some((_, key)) = identities
                .iter()
                .find(|(owner, _)| owner.parent() == parent.parent())
        {
            commands
                .entity(request.entity)
                .insert(KeyPrepared(Some(Ok(KeyMaterial {
                    id: key.id,
                    seed: key.seed.clone(),
                    reused: false,
                }))));
            continue;
        }
        if active.contains(request.entity) {
            commands
                .entity(request.entity)
                .insert(KeyPrepared(Some(Ok(KeyMaterial {
                    id: Uuid::from_u128(7),
                    seed: zeroize::Zeroizing::new([3; 32]),
                    reused: false,
                }))));
        }
    }
}

fn respond(
    mut requests: MessageReader<SendRequest>,
    active: Query<&ChildOf, With<Connection>>,
    gateways: Query<(&ChildOf, &Id, Has<Approved>), With<Gateway>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(owner) = active.get(request.entity) else {
            continue;
        };
        let Some((_, remote_id, approved)) = gateways
            .iter()
            .find(|(parent, _, _)| parent.parent() == owner.parent())
        else {
            continue;
        };
        let mut target = commands.entity(request.entity);
        match &request.request {
            Request::AuthorizeDevice => {
                target.insert((
                    Authorized,
                    Authorization {
                        user_code: "ABCD-EFGH".into(),
                        verification_uri: "https://accounts.example/device".into(),
                    },
                    Grant {
                        code: "private-grant".into(),
                        expires: Instant::now() + Duration::from_secs(60),
                        interval: 5,
                    },
                ));
            }
            Request::Token { device_code } => {
                assert_eq!(device_code, "private-grant");
                if approved {
                    target.insert(SessionToken("private-session".into()));
                } else {
                    target.insert(Waiting);
                }
            }
            Request::RegisterDevice { session_token, .. } => {
                assert_eq!(session_token, "private-session");
                target.insert(Registered);
            }
            Request::Challenge { .. } => {
                target.insert(Challenge("05".repeat(32)));
            }
            Request::Authenticate { signature } => {
                let key = Ed25519KeyPair::from_seed_unchecked(&[3; 32]).unwrap();
                let mut bytes = Vec::new();
                for offset in (0..signature.len()).step_by(2) {
                    let pair = signature.get(offset..offset + 2).unwrap();
                    bytes.push(u8::from_str_radix(pair, 16).unwrap());
                }
                UnparsedPublicKey::new(&ED25519, key.public_key())
                    .verify(&[5; 32], &bytes)
                    .unwrap();
                target.insert(Verified);
            }
            Request::Account => {
                target.insert(RemoteAccount(remote_id.0.parse().unwrap()));
            }
            #[cfg(feature = "cloud")]
            Request::Profiles { .. } | Request::ChangeProfile(_) => {
                panic!("Profile synchronization needs the dedicated gateway fixture")
            }
            #[cfg(feature = "cloud")]
            Request::Assertion | Request::ControlAccess { .. } => {
                panic!("Control access needs the real issuer fixture")
            }
        }
    }
}

fn delay(
    mut requests: MessageReader<PollRequest>,
    active: Query<&ChildOf, With<Connection>>,
    gateways: Query<&ChildOf, With<Gateway>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        assert!(request.seconds > 0);
        if active.get(request.entity).is_ok_and(|parent| {
            gateways
                .iter()
                .any(|gateway| gateway.parent() == parent.parent())
        }) {
            commands.entity(request.entity).insert(PollReady);
        }
    }
}
