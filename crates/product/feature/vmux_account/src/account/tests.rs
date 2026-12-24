use super::*;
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
use crate::{CreateRequest, Error, Failure, MutationCompleted, RenameRequest, Root};
use crate::{Owner, Profile};
#[cfg(feature = "profile-sync")]
use bevy_ecs::system::RunSystemOnce;
#[cfg(feature = "profile-sync")]
use ring::rand::SecureRandom;
use ring::signature::KeyPair;
#[cfg(feature = "profile-sync")]
use std::io::{Read, Write};
use uuid::Uuid;
use vmux_ecs::{ProfileId, Ready, Revision, Uuid as Id};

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
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            self.app.update();
            if let Some(entity) = self.connection()
                && self.app.world().get::<Phase>(entity) == Some(&expected)
            {
                return entity;
            }
            if let Some(error) = self.app.world().get::<crate::ConnectionError>(self.root) {
                panic!("connection failed: {:?}", error.0);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "connection timed out waiting for {:?}; current: {:?}",
                std::mem::discriminant(&expected),
                self.connection()
                    .and_then(|entity| self.app.world().get::<Phase>(entity))
                    .map(std::mem::discriminant)
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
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
    fn at(data: &std::path::Path) -> Self {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            AccountPlugin,
            crate::local::LocalPlugin,
        ));
        let root = app.world_mut().spawn(Root::at(data, "personal")).id();
        let mut fixture = Self { app, root };
        fixture.ready();
        fixture
    }

    #[cfg(feature = "profile-sync")]
    fn transfer(&mut self) {
        self.app.add_plugins((
            vmux_feature::FeaturePlugin,
            crate::sync_runtime::ProfileSyncPlugin,
        ));
        let provider = self
            .app
            .world_mut()
            .spawn((
                vmux_feature::Provider::bundle("development"),
                vmux_feature::ReleaseProvider,
            ))
            .id();
        self.app.world_mut().spawn((
            Name::new("Installation flags"),
            vmux_feature::InstallationScope,
            vmux_feature::flag::Context::installation("device-a"),
        ));
        self.app.world_mut().write_message(vmux_feature::Tick(1000));
        let document = vmux_feature::snapshot::Document::try_from(
            br#"{"schema_version":1,"environment":"development","revision":1,"issued_at":1000,"valid_until":2000,"flags":{"profile.sync":true}}"#.as_slice(),
        )
        .unwrap();
        self.app.world_mut().write_message(vmux_feature::Receive {
            receipt: None,
            provider,
            generation: 0,
            document,
            source: vmux_feature::flag::Source::Cloud,
        });
        self.app.update();
    }

    #[cfg(feature = "profile-sync")]
    fn flag(&mut self, revision: u64, enabled: bool) {
        let world = self.app.world_mut();
        let provider = world
            .query_filtered::<Entity, With<vmux_feature::Provider>>()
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
        world.write_message(vmux_feature::Receive {
            receipt: None,
            provider,
            generation: 0,
            document: vmux_feature::snapshot::Document::try_from(bytes.as_slice()).unwrap(),
            source: vmux_feature::flag::Source::Cloud,
        });
        self.app.update();
    }

    #[cfg(feature = "profile-sync")]
    fn upload(&mut self) -> crate::sync::UploadRequest {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            self.app.update();
            let request = self
                .app
                .world_mut()
                .resource_mut::<Messages<crate::sync::UploadRequest>>()
                .drain()
                .next();
            if let Some(request) = request {
                return request;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "selected Profile was not dispatched"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[cfg(feature = "profile-sync")]
    fn listed(&mut self, records: Vec<vmux_ecs::record::Record>) {
        self.page(records, None);
    }

    #[cfg(feature = "profile-sync")]
    fn page(&mut self, records: Vec<vmux_ecs::record::Record>, next: Option<Uuid>) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            self.app.update();
            let request = self
                .app
                .world_mut()
                .resource_mut::<Messages<crate::sync::ListRequest>>()
                .drain()
                .next();
            if let Some(request) = request {
                self.app.world_mut().entity_mut(request.entity).insert(
                    crate::cloud::transport::Reply(Some(Ok(crate::wire::Response::Entities {
                        entities: records,
                        next,
                    }))),
                );
                self.app.update();
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "remote Profile enumeration did not start"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[cfg(feature = "profile-sync")]
    fn native(&mut self) {
        let port = std::env::var("VMUX_LOCAL_CLOUD_TEST_ACCOUNT_PORT")
            .expect("local Account test port")
            .parse()
            .unwrap();
        std::env::var("VMUX_LOCAL_QUIC_FINGERPRINT").expect("exact local certificate fingerprint");
        let mut seed = [0; 32];
        ring::rand::SystemRandom::new().fill(&mut seed).unwrap();
        self.app
            .add_plugins((crate::cloud::transport::TransportPlugin, GatewayPlugin));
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
        let port = std::env::var("VMUX_LOCAL_CLOUD_TEST_HTTP_PORT")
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
        let body = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("user_code", &code)
            .append_pair("token", token)
            .finish();
        NativeHttp::request(port, "POST", "/development/devices/approve", &body);
        self.phase(Phase::Connected);
    }

    #[cfg(feature = "profile-sync")]
    fn synced(&mut self, profile: Uuid, remote_revision: u64) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            self.app.update();
            let world = self.app.world_mut();
            let committed = world
                .query_filtered::<(
                    &Id,
                    &Revision,
                    &crate::RemoteRevision,
                    &crate::SyncedRevision,
                ), (With<Profile>, Without<crate::mutations::Proposal>)>()
                .iter(world)
                .any(|(id, local, remote, synced)| {
                    id.0 == profile.to_string()
                        && remote.0 == remote_revision
                        && synced.0 == local.0
                });
            if committed {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "native Profile synchronization did not commit"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[cfg(feature = "profile-sync")]
    fn remote(&mut self, profile: Uuid, revision: u64) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        loop {
            self.app.update();
            let world = self.app.world_mut();
            let found = world
                .query_filtered::<(&Id, &Revision), With<crate::RemoteProfile>>()
                .iter(world)
                .any(|(id, current)| id.0 == profile.to_string() && current.0 == revision);
            if found {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "native remote Profile enumeration did not complete"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[cfg(feature = "profile-sync")]
    fn conflict(&mut self, profile: Uuid) -> Uuid {
        let root = self.root;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            self.app.update();
            let current = self
                .app
                .world_mut()
                .run_system_once(move |projection: crate::SyncProjection| {
                    let (_, busy, conflicted) = projection.activity(root, profile);
                    if busy || !conflicted {
                        return None;
                    }
                    projection.conflict(root, profile).map(|value| value.0)
                })
                .unwrap();
            if let Some(current) = current {
                return current;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Profile conflict did not settle"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    #[cfg(feature = "profile-sync")]
    fn received(&self, id: Uuid, revision: u64, name: Option<&str>) -> vmux_ecs::record::Record {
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
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            self.app.update();
            let world = self.app.world_mut();
            let found = world
                .query_filtered::<(Entity, &Id, &Name, &ProfileId), (With<Profile>, Without<crate::mutations::Proposal>)>()
                .iter(world)
                .find(|(_, current, current_name, _)| {
                    current.0 == id.to_string() && current_name.as_str() == name
                })
                .map(|(entity, _, _, directory)| (entity, directory.0.clone()));
            if let Some(found) = found {
                return found;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "remote Profile name was not committed"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn ready(&mut self) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            self.app.update();
            if self.app.world().get::<Ready>(self.root).is_some() {
                return;
            }
            if let Some(error) = self.app.world().get::<Error>(self.root) {
                panic!("account load failed: {:?}", error.0)
            }
            assert!(
                std::time::Instant::now() < deadline,
                "account load timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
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
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            self.app.update();
            let results: Vec<_> = self
                .app
                .world_mut()
                .resource_mut::<Messages<MutationCompleted>>()
                .drain()
                .collect();
            for result in results {
                if result.operation_id == id {
                    return result;
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "profile mutation timed out"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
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
        let mut stream = std::net::TcpStream::connect_timeout(
            &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
            std::time::Duration::from_secs(5),
        )
        .unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        stream
            .set_write_timeout(Some(std::time::Duration::from_secs(10)))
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
                        expires: std::time::Instant::now() + std::time::Duration::from_secs(60),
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
                let key = ring::signature::Ed25519KeyPair::from_seed_unchecked(&[3; 32]).unwrap();
                let mut bytes = Vec::new();
                for offset in (0..signature.len()).step_by(2) {
                    let pair = signature.get(offset..offset + 2).unwrap();
                    bytes.push(u8::from_str_radix(pair, 16).unwrap());
                }
                ring::signature::UnparsedPublicKey::new(
                    &ring::signature::ED25519,
                    key.public_key(),
                )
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
