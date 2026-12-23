use std::sync::mpsc::Receiver;
use std::time::{SystemTime, UNIX_EPOCH};

use super::*;
use crate::flag::{Configuration, Context as FlagContext, Subject, SubjectKind};
use crate::manifest::FeatureManifestSource;
use crate::runtime::Lease;
use crate::snapshot::Document;
use crate::{Current, Definition, Provider, Tick};
use vmux_test::{MockHttpRequests, MockHttpServer, TestAppExt, TestJobWake};

struct FixtureFeature;

impl FeatureManifestSource for FixtureFeature {
    const SOURCE: &'static str =
        r#"(flags:[(key:"account.cloud",type:Boolean,class:Release,default:Boolean(false))])"#;

    fn cache() -> &'static std::sync::OnceLock<crate::manifest::FeatureManifest> {
        static CACHE: std::sync::OnceLock<crate::manifest::FeatureManifest> =
            std::sync::OnceLock::new();
        &CACHE
    }
}

pub(crate) struct Server {
    pub(crate) url: String,
    inner: MockHttpServer,
}

impl Server {
    pub(crate) fn new(replies: Vec<String>) -> Self {
        let inner = MockHttpServer::new("/v1/flags/snapshot", replies);
        let url = inner.url().to_string();
        Self { url, inner }
    }

    pub(crate) fn reply(status: u16, body: &str, etag: &str) -> String {
        MockHttpServer::reply(status, body, &[("ETag", etag)])
    }

    pub(crate) fn requests(&self) -> &MockHttpRequests {
        self.inner.requests()
    }
}

struct Fixture {
    app: App,
    provider: Entity,
    flag: Entity,
    server: Server,
}

impl Fixture {
    fn new(replies: Vec<String>) -> Self {
        let server = Server::new(replies);
        let mut app = App::new();
        app.add_plugins((
            crate::RegistryPlugin,
            vmux_job::JobsPlugin,
            crate::FeaturePlugin,
            crate::clock::ClockPlugin,
            HttpPlugin,
            crate::manifest::FeaturePlugin::<FixtureFeature>::default(),
        ));
        let source = app
            .world_mut()
            .query_filtered::<Entity, With<crate::manifest::FeatureManifestOwner<FixtureFeature>>>()
            .single(app.world())
            .unwrap();
        let scope = app
            .world_mut()
            .spawn((
                Name::new("Installation flags"),
                FlagContext {
                    generation: 0,
                    subject: Subject {
                        kind: SubjectKind::Installation,
                        key: "device-a".into(),
                    },
                    attributes: Default::default(),
                },
            ))
            .id();
        let provider = app
            .world_mut()
            .spawn((
                Provider::bundle("production"),
                Endpoint::new(&server.url).unwrap(),
            ))
            .id();
        let flag = app
            .world_mut()
            .spawn(Definition::bundle(
                provider,
                source,
                0,
                scope,
                &FixtureFeature::manifest().flags[0],
            ))
            .id();
        Self {
            app,
            provider,
            flag,
            server,
        }
    }

    fn fetch(&mut self) -> String {
        self.app
            .world_mut()
            .get_mut::<PollState>(self.provider)
            .unwrap()
            .next_at = 0;
        let provider = self.provider;
        self.app
            .drive_until(Duration::from_secs(5), |world| {
                let state = world.get::<PollState>(provider).unwrap();
                state.pending.is_none() && state.next_at > 0
            })
            .expect("production HTTP plugin did not complete its fetch");
        self.server
            .inner
            .requests()
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
    }

    fn enabled(&self) -> bool {
        self.app.world().get::<Current>(self.flag).unwrap().0
    }

    fn wakes(&mut self) -> Receiver<()> {
        let (wake, rx) = TestJobWake::channel(8);
        self.app.insert_resource(wake);
        rx
    }

    fn document(revision: u64, until: u64) -> String {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        serde_json::to_string(&Document {
            schema_version: 1,
            environment: "production".into(),
            revision,
            issued_at: now,
            valid_until: until,
            flags: std::collections::BTreeMap::from([(
                "account.cloud".into(),
                Configuration::boolean(true),
            )]),
        })
        .unwrap()
    }
}

#[test]
fn conditional_get_and_refresh_failure_keep_content_without_extending_its_expiry() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut fixture = Fixture::new(vec![
        Server::reply(200, &Fixture::document(1, now + 100), "\"r1\""),
        Server::reply(304, "", "\"r1\""),
        Server::reply(503, "unavailable", "\"r1\""),
    ]);
    let request = fixture.fetch();
    assert!(request.starts_with("GET /v1/flags/snapshot?environment=production HTTP/1.1\r\n"));
    assert!(!request.to_lowercase().contains("if-none-match:"));
    assert!(fixture.enabled());
    let expiry = fixture
        .app
        .world()
        .get::<Lease>(fixture.provider)
        .unwrap()
        .valid_until;
    let request = fixture.fetch();
    assert!(request.to_lowercase().contains("if-none-match: \"r1\"\r\n"));
    assert!(fixture.enabled());
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Lease>(fixture.provider)
            .unwrap()
            .valid_until,
        expiry
    );
    fixture.fetch();
    assert!(fixture.enabled());
    assert!(
        fixture
            .app
            .world()
            .get::<PollState>(fixture.provider)
            .unwrap()
            .etag
            .is_none()
    );
    fixture.app.world_mut().write_message(Tick(expiry));
    fixture.app.update();
    assert!(!fixture.enabled());
}

#[test]
fn malformed_response_cannot_install_its_validator_or_replace_the_last_revision() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut fixture = Fixture::new(vec![
        Server::reply(200, &Fixture::document(1, now + 100), "\"valid\""),
        Server::reply(200, "{\"schema_version\":999}", "\"invalid\""),
        Server::reply(200, &Fixture::document(2, now + 100), "\"valid2\""),
    ]);
    fixture.fetch();
    assert!(fixture.enabled());
    fixture.fetch();
    assert!(fixture.enabled());
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Revision>(fixture.provider)
            .unwrap()
            .0,
        1
    );
    let request = fixture.fetch();
    assert!(!request.to_lowercase().contains("if-none-match:"));
    assert!(fixture.enabled());
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Revision>(fixture.provider)
            .unwrap()
            .0,
        2
    );
}

#[test]
fn a_rejected_foreign_environment_echo_cannot_install_a_validator_or_new_authentication() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let valid = Fixture::document(1, now + 100);
    let foreign = valid.replace("production", "foreign");
    let mut fixture = Fixture::new(vec![
        Server::reply(200, &valid, "\"valid\""),
        Server::reply(200, &foreign, "\"foreign\""),
        Server::reply(200, &Fixture::document(2, now + 100), "\"next\""),
    ]);
    let source = fixture
        .app
        .world_mut()
        .spawn((
            Credential::new(
                "fixture-control-token".into(),
                uuid::Uuid::new_v4(),
                uuid::Uuid::new_v4(),
                uuid::Uuid::new_v4(),
                "production".into(),
                now + 100,
            )
            .unwrap(),
            Revision(1),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.provider)
        .insert(CredentialSource(source));
    fixture.fetch();
    assert!(
        fixture
            .app
            .world()
            .get::<Authentication>(fixture.provider)
            .is_some()
    );
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.provider)
        .remove::<Authentication>();
    fixture.fetch();
    assert!(fixture.enabled());
    assert!(
        fixture
            .app
            .world()
            .get::<Authentication>(fixture.provider)
            .is_none()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<PollState>(fixture.provider)
            .unwrap()
            .etag
            .is_none()
    );
    let next = fixture.fetch();
    assert!(!next.to_lowercase().contains("if-none-match:"));
    assert!(
        fixture
            .app
            .world()
            .get::<Authentication>(fixture.provider)
            .is_some()
    );
}

#[test]
fn an_expired_conditional_response_cannot_renew_a_snapshot_lease() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut fixture = Fixture::new(vec![
        Server::reply(200, &Fixture::document(1, now + 100), "\"r1\""),
        Server::reply(304, "", "\"r1\""),
    ]);
    fixture.fetch();
    assert!(fixture.enabled());
    fixture.app.world_mut().write_message(Tick(now + 100));
    fixture.app.update();
    assert!(!fixture.enabled());
    fixture.fetch();
    assert!(!fixture.enabled());
}

#[test]
fn endpoint_configuration_refuses_credentials_and_public_cleartext() {
    for url in [
        "http://api.vmux.ai/v1/flags/snapshot",
        "https://user:secret@api.vmux.ai/v1/flags/snapshot",
        "https://api.vmux.ai/other",
        "https://api.vmux.ai/v1/flags/snapshot?environment=other",
    ] {
        assert!(Endpoint::new(url).is_err(), "{url}");
    }
    assert!(Endpoint::new("https://api.vmux.ai/v1/flags/snapshot").is_ok());
}

#[test]
fn lease_expiry_wakes_an_idle_host_before_the_next_network_poll() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut fixture = Fixture::new(vec![Server::reply(
        200,
        &Fixture::document(1, now + 2),
        "\"r1\"",
    )]);
    let wake = fixture.wakes();
    fixture.fetch();
    fixture.app.update();
    while wake.try_recv().is_ok() {}
    assert!(fixture.enabled());
    wake.recv_timeout(Duration::from_secs(3))
        .expect("lease timer must wake an idle host");
    fixture.app.update();
    assert!(!fixture.enabled());
}

#[test]
fn replacing_the_provider_endpoint_closes_admission_until_its_own_fetch_completes() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut fixture = Fixture::new(vec![Server::reply(
        200,
        &Fixture::document(1, now + 100),
        "\"r1\"",
    )]);
    fixture.fetch();
    assert!(fixture.enabled());
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.provider)
        .insert(Endpoint::new(&fixture.server.url).unwrap());
    fixture.app.update();
    assert!(!fixture.enabled());
}

#[test]
fn environment_change_accepts_its_own_revision_sequence() {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let staging = Document {
        schema_version: 1,
        environment: "staging".into(),
        revision: 1,
        issued_at: now,
        valid_until: now + 100,
        flags: std::collections::BTreeMap::from([(
            "account.cloud".into(),
            Configuration::boolean(false),
        )]),
    };
    let mut fixture = Fixture::new(vec![
        Server::reply(200, &Fixture::document(5, now + 100), "\"prod5\""),
        Server::reply(200, &serde_json::to_string(&staging).unwrap(), "\"stage1\""),
    ]);
    fixture.fetch();
    assert!(fixture.enabled());
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.provider)
        .insert(Name::new("staging"));
    let request = fixture.fetch();
    assert!(request.starts_with("GET /v1/flags/snapshot?environment=staging HTTP/1.1\r\n"));
    assert!(!request.to_lowercase().contains("if-none-match:"));
    assert!(!fixture.enabled());
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Revision>(fixture.provider)
            .unwrap()
            .0,
        1
    );
}
