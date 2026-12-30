use super::*;
use crate::feature_flags::administration;
use crate::feature_flags::ui::FeaturesPage;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{OnceLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use vmux_api::BinEvent;
use vmux_api::page::UiPermissionQuery;
use vmux_ecs::{OperationBundle, UiEvent};
use vmux_feature::RegistryPlugin;
use vmux_feature::manifest::{
    FeatureDeclaration, FeatureManifest, FeatureManifestOwner, FeaturePlugin,
};
use vmux_flag::flag::{Context as FlagContext, Value};
use vmux_flag::http::{AdminEndpointSchema, AdminEndpointSpec};

struct Server {
    url: String,
    started: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl Server {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let (send, started) = mpsc::channel();
        let (release, receive) = mpsc::channel();
        let worker = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut header = Vec::new();
            let mut byte = [0];
            while !header.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                header.push(byte[0]);
                assert!(header.len() < 8192);
            }
            let header_text = String::from_utf8(header).unwrap();
            let length = header_text
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .map(|(_, value)| value.trim().parse::<usize>().unwrap())
                .unwrap_or(0);
            assert!(length <= 65536);
            let mut body = vec![0; length];
            stream.read_exact(&mut body).unwrap();
            send.send(()).unwrap();
            receive.recv_timeout(Duration::from_secs(5)).unwrap();
            let body=br#"{"schema_version":1,"environment":"development","revision":1,"capabilities":{"edit":true,"review":true,"publish":true},"flags":{"published.flag":true},"draft":null,"history":[]}"#;
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
            stream.write_all(body).unwrap();
        });
        Self {
            url,
            started,
            release,
            worker: Some(worker),
        }
    }

    fn rollback_script() -> (Self, mpsc::Receiver<administration::Rollback>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let (started_send, started) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let (capture, captured) = mpsc::channel();
        let worker = thread::spawn(move || {
            for index in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    headers.push(byte[0]);
                    assert!(headers.len() <= 16384);
                }
                let headers = String::from_utf8(headers).unwrap();
                let mut length = 0;
                for line in headers.lines() {
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
                assert!(length <= 65536);
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let request = if index == 0 {
                    assert!(headers.starts_with("GET /v1/flag-environments/development HTTP/1.1"));
                    None
                } else {
                    assert!(
                        headers.starts_with(
                            "POST /v1/flag-environments/development/rollback HTTP/1.1"
                        )
                    );
                    let request: administration::Rollback = serde_json::from_slice(&body).unwrap();
                    capture.send(request.clone()).unwrap();
                    Some(request)
                };
                started_send.send(()).unwrap();
                released.recv_timeout(Duration::from_secs(5)).unwrap();
                let (status, bytes) = if index == 1 {
                    (503, b"{}".to_vec())
                } else {
                    let operation_id = request
                        .as_ref()
                        .map_or("original".into(), |request| request.operation_id.clone());
                    let snapshot = Self::rollback_snapshot(index == 0, operation_id);
                    (200, serde_json::to_vec(&snapshot).unwrap())
                };
                write!(stream,"HTTP/1.1 {status} Result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",bytes.len()).unwrap();
                stream.write_all(&bytes).unwrap();
            }
        });
        (
            Self {
                url,
                started,
                release,
                worker: Some(worker),
            },
            captured,
        )
    }

    fn rollback_snapshot(enabled: bool, operation_id: String) -> Snapshot {
        let revision = if enabled { 2 } else { 3 };
        let flags = BTreeMap::from([("published.flag".into(), Configuration::boolean(enabled))]);
        Snapshot {
            schema_version: 2,
            environment: "development".into(),
            revision,
            capabilities: Capabilities {
                edit: false,
                review: false,
                publish: true,
                audit: true,
            },
            flags: flags.clone(),
            draft: None,
            history: vec![
                Publication {
                    operation_id: "first".into(),
                    draft_id: "first".into(),
                    draft_revision: 1,
                    revision: 1,
                    actor: "operator".into(),
                    created_at: 1,
                    flags: BTreeMap::from([(
                        "published.flag".into(),
                        Configuration::boolean(false),
                    )]),
                },
                Publication {
                    operation_id: operation_id.clone(),
                    draft_id: operation_id,
                    draft_revision: 1,
                    revision,
                    actor: "operator".into(),
                    created_at: 2,
                    flags,
                },
            ],
        }
    }

    fn audit_script() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let (send, started) = mpsc::channel();
        let (release, receive) = mpsc::channel();
        let worker = thread::spawn(move || {
            for index in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut headers = Vec::new();
                while !headers.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    headers.push(byte[0]);
                    assert!(headers.len() <= 16384);
                }
                let headers = String::from_utf8(headers).unwrap();
                if index == 0 {
                    assert!(headers.starts_with("GET /v1/flag-environments/development HTTP/1.1"));
                } else {
                    assert!(headers.starts_with(
                        "GET /v1/flag-environments/development/audit?limit=128&before=3 HTTP/1.1"
                    ));
                }
                send.send(()).unwrap();
                receive.recv_timeout(Duration::from_secs(5)).unwrap();
                let mut publications = Vec::new();
                let range = if index == 0 { 3..=130 } else { 1..=2 };
                for revision in range {
                    publications.push(Publication {
                        operation_id: format!("publication-{revision}"),
                        draft_id: format!("draft-{revision}"),
                        draft_revision: 1,
                        revision,
                        actor: "operator".into(),
                        created_at: revision,
                        flags: BTreeMap::from([(
                            "published.flag".into(),
                            Configuration::boolean(revision >= 3),
                        )]),
                    });
                }
                let body = if index == 0 {
                    serde_json::to_vec(&Snapshot {
                        schema_version: 2,
                        environment: "development".into(),
                        revision: 130,
                        capabilities: Capabilities {
                            edit: true,
                            review: true,
                            publish: true,
                            audit: true,
                        },
                        flags: BTreeMap::from([(
                            "published.flag".into(),
                            Configuration::boolean(true),
                        )]),
                        draft: Some(administration::Draft {
                            id: "editable".into(),
                            revision: 1,
                            base_revision: 130,
                            reviewed_revision: None,
                            flags: BTreeMap::from([(
                                "published.flag".into(),
                                Configuration::boolean(false),
                            )]),
                        }),
                        history: publications,
                    })
                    .unwrap()
                } else {
                    publications.reverse();
                    serde_json::to_vec(&administration::AuditPage {
                        environment: "development".into(),
                        publications,
                        next: None,
                    })
                    .unwrap()
                };
                write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        Self {
            url,
            started,
            release,
            worker: Some(worker),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.release.send(());
        if let Some(worker) = self.worker.take() {
            worker.join().unwrap();
        }
    }
}

struct Fixture {
    app: App,
    page: Entity,
    endpoint: Entity,
}

fn test_endpoint(
    url: &str,
    environment: &str,
    credential: Option<String>,
    schema: u32,
) -> Endpoint {
    let endpoint = Endpoint::try_from(AdminEndpointSpec {
        url,
        environment,
        credential,
    })
    .unwrap();
    Endpoint::try_from(AdminEndpointSchema(endpoint, schema)).unwrap()
}

struct DeclaredFeature;

impl DeclaredFeature {
    const MANIFEST: FeatureDeclaration<Self> = FeatureDeclaration::new(
        r#"(flags: [(key: "declared.flag", class: Config, default: false)])"#,
        || {
            static CACHE: OnceLock<FeatureManifest> = OnceLock::new();
            &CACHE
        },
    );
}

impl Fixture {
    fn new(server: &Server) -> Self {
        Self::with_schema(server, 1)
    }

    fn with_schema(server: &Server, schema: u32) -> Self {
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::UiIpcPlugin,
            vmux_job::JobsPlugin,
            vmux_flag::RuntimePlugin,
            FeatureHostPlugin,
        ));
        let endpoint = test_endpoint(
            &server.url,
            "development",
            Some("fixture-credential".into()),
            schema,
        );
        let owner = app
            .world_mut()
            .spawn((
                Name::new("development"),
                vmux_flag::Provider,
                endpoint.clone(),
            ))
            .id();
        let page = app
            .world_mut()
            .spawn((
                Name::new("Flags test page"),
                Context::default(),
                Selection::default(),
            ))
            .id();
        let mut commands = app.world_mut().commands();
        let mut context = Context {
            endpoint: Some(owner),
            ..Default::default()
        };
        context.configuration = EndpointSummary::from(&endpoint).fingerprint;
        context.environment = endpoint.environment.clone();
        let operation = commands
            .spawn((
                OperationBundle::named("feature.inspect"),
                ChildOf(page),
                Pending {
                    endpoint: owner,
                    generation: context.generation,
                    configuration: context.configuration,
                    preserve: true,
                    read_only: true,
                },
                client::Load(client::AdminHttpClient::from(&endpoint)),
            ))
            .id();
        context.pending = Some(operation);
        commands.entity(page).insert(context);
        app.world_mut().flush();
        Self {
            app,
            page,
            endpoint: owner,
        }
    }

    fn wait_for_request(&mut self, server: &Server) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            if server.started.try_recv().is_ok() {
                return;
            }
            assert!(Instant::now() < deadline, "native request did not start");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn drain(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self
            .app
            .world()
            .get::<Context>(self.page)
            .unwrap()
            .pending
            .is_some()
        {
            self.app.update();
            assert!(Instant::now() < deadline, "native receipt did not drain");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn flags(&mut self) -> Vec<String> {
        let mut flags = self
            .app
            .world_mut()
            .query::<(&Name, &ChildOf, &FlagEntry)>();
        let mut names = Vec::new();
        for (name, owner, _) in flags.iter(self.app.world()) {
            if owner.parent() == self.page {
                names.push(name.as_str().to_string());
            }
        }
        names.sort();
        names
    }
}

#[test]
fn changed_credentials_and_namespace_reject_a_late_administration_response() {
    let server = Server::new();
    let mut fixture = Fixture::new(&server);
    fixture.wait_for_request(&server);
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.endpoint)
        .insert(test_endpoint(
            &server.url,
            "other",
            Some("replacement-credential".into()),
            1,
        ));
    server.release.send(()).unwrap();
    fixture.drain();
    assert!(fixture.flags().is_empty());
    assert!(
        !fixture
            .app
            .world()
            .get::<Context>(fixture.page)
            .unwrap()
            .capabilities
            .publish
    );
}

#[test]
fn inspector_includes_published_and_declared_flags_without_staging_defaults() {
    let server = Server::new();
    let mut fixture = Fixture::new(&server);
    fixture.app.add_plugins((
        RegistryPlugin,
        FeaturePlugin::new(DeclaredFeature::MANIFEST),
    ));
    let source = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<FeatureManifestOwner<DeclaredFeature>>>()
        .single(fixture.app.world())
        .unwrap();
    let scope = fixture
        .app
        .world_mut()
        .spawn(FlagContext::installation("inspection-fixture"))
        .id();
    fixture.app.world_mut().spawn(vmux_flag::Definition::bundle(
        fixture.endpoint,
        source,
        0,
        scope,
        &DeclaredFeature::MANIFEST.manifest().flags[0],
    ));
    fixture.wait_for_request(&server);
    server.release.send(()).unwrap();
    fixture.drain();
    assert_eq!(fixture.flags(), ["declared.flag", "published.flag"]);
    let mut flags = fixture.app.world_mut().query::<(&Name, &FlagEntry)>();
    let declared = flags
        .iter(fixture.app.world())
        .find(|(name, _)| name.as_str() == "declared.flag")
        .unwrap()
        .1;
    assert!(!FlagStatus::from(declared).unsaved);
}

#[test]
fn failed_environment_switch_cannot_display_the_previous_environment_values() {
    let server = Server::new();
    let mut fixture = Fixture::new(&server);
    fixture.wait_for_request(&server);
    server.release.send(()).unwrap();
    fixture.drain();
    assert_eq!(fixture.flags(), ["published.flag"]);
    let other = Server::new();
    fixture.app.world_mut().spawn(test_endpoint(
        &other.url,
        "other",
        Some("other-credential".into()),
        1,
    ));
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.page,
        payload: FeaturesOpenRequest {
            environment: "other".into(),
        },
    });
    fixture.wait_for_request(&other);
    other.release.send(()).unwrap();
    fixture.drain();
    let context = fixture.app.world().get::<Context>(fixture.page).unwrap();
    assert_eq!(context.environment, "other");
    assert!(!context.error.is_empty());
    assert!(!context.capabilities.publish);
    assert!(fixture.flags().is_empty());
}

#[test]
fn publication_refresh_unblocks_edits_only_after_the_reviewed_draft_is_retired() {
    for (draft_id, revision, editable) in [
        (Some("reviewed"), 2, false),
        (Some("reviewed"), 3, true),
        (Some("replacement"), 2, true),
        (None, 0, true),
    ] {
        let server = Server::new();
        let mut fixture = Fixture::new(&server);
        fixture.wait_for_request(&server);
        server.release.send(()).unwrap();
        fixture.drain();
        let operation_id = uuid::Uuid::new_v4().to_string();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.page)
            .insert(PublicationAttempt(administration::Publish {
                operation_id: operation_id.clone(),
                draft_id: "reviewed".into(),
                expected_revision: 2,
                base_revision: 1,
            }));
        let configuration = fixture
            .app
            .world()
            .get::<Context>(fixture.page)
            .unwrap()
            .configuration;
        fixture.app.world_mut().write_message(Received {
            page: fixture.page,
            endpoint: fixture.endpoint,
            generation: 0,
            configuration,
            preserve: true,
            snapshot: Snapshot {
                schema_version: 1,
                environment: "development".into(),
                revision: 1,
                capabilities: Capabilities {
                    audit: true,
                    edit: true,
                    review: true,
                    publish: true,
                },
                flags: BTreeMap::from([("published.flag".into(), Configuration::boolean(true))]),
                draft: draft_id.map(|id| administration::Draft {
                    id: id.into(),
                    revision,
                    base_revision: 1,
                    reviewed_revision: None,
                    flags: BTreeMap::from([(
                        "published.flag".into(),
                        Configuration::boolean(true),
                    )]),
                }),
                history: Vec::new(),
            },
        });
        fixture.app.update();
        fixture.app.world_mut().trigger(UiEvent {
            page: fixture.page,
            payload: DraftEditRequest {
                key: "published.flag".into(),
                enabled: false,
            },
        });
        let world = fixture.app.world_mut();
        let flag = world.query::<&FlagEntry>().single(world).unwrap();
        assert_eq!(FlagStatus::from(flag).unsaved, editable);
        if !editable {
            assert_eq!(
                world
                    .get::<PublicationAttempt>(fixture.page)
                    .unwrap()
                    .0
                    .operation_id,
                operation_id
            );
        }
    }
}

#[test]
fn an_unrelated_snapshot_cannot_acknowledge_a_saved_draft() {
    let server = Server::new();
    let mut fixture = Fixture::new(&server);
    let old = fixture
        .app
        .world()
        .get::<Context>(fixture.page)
        .unwrap()
        .pending
        .unwrap();
    fixture.app.world_mut().despawn(old);
    let endpoint = fixture
        .app
        .world()
        .get::<Endpoint>(fixture.endpoint)
        .unwrap()
        .clone();
    let request = administration::Save {
        operation_id: uuid::Uuid::new_v4().to_string(),
        draft_id: "intended-draft".into(),
        expected_revision: 0,
        base_revision: 1,
        changes: BTreeMap::from([("published.flag".into(), Configuration::boolean(false))]),
    };
    let mut context = fixture
        .app
        .world_mut()
        .entity_mut(fixture.page)
        .take::<Context>()
        .unwrap();
    let mut commands = fixture.app.world_mut().commands();
    let operation = commands
        .spawn((
            OperationBundle::named("feature.admin"),
            ChildOf(fixture.page),
            Pending {
                endpoint: context.endpoint.unwrap(),
                generation: context.generation,
                configuration: context.configuration,
                preserve: false,
                read_only: false,
            },
            request,
            client::Save(client::AdminHttpClient::from(&endpoint)),
        ))
        .id();
    context.pending = Some(operation);
    commands.entity(fixture.page).insert(context);
    fixture.app.world_mut().flush();
    fixture.wait_for_request(&server);
    server.release.send(()).unwrap();
    fixture.drain();
    assert!(fixture.flags().is_empty());
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Context>(fixture.page)
            .unwrap()
            .error,
        "features-invalid-snapshot"
    );
}

#[test]
fn a_publisher_can_rollback_without_manage_and_retry_keeps_the_operation_identity() {
    let (server, captured) = Server::rollback_script();
    let mut fixture = Fixture::with_schema(&server, 2);
    fixture.wait_for_request(&server);
    server.release.send(()).unwrap();
    fixture.drain();
    assert!(
        !fixture
            .app
            .world()
            .get::<Context>(fixture.page)
            .unwrap()
            .capabilities
            .edit
    );
    for index in 0..2 {
        fixture.app.world_mut().trigger(UiEvent {
            page: fixture.page,
            payload: FlagRollbackRequest { revision: 1 },
        });
        fixture.wait_for_request(&server);
        server.release.send(()).unwrap();
        fixture.drain();
        let revision = fixture
            .app
            .world()
            .get::<Context>(fixture.page)
            .unwrap()
            .revision;
        assert_eq!(revision, if index == 0 { 2 } else { 3 });
    }
    let first = captured.recv().unwrap();
    let retry = captured.recv().unwrap();
    assert_eq!(first.operation_id, retry.operation_id);
    assert_eq!(first.base_revision, 2);
    assert_eq!(first.target_revision, 1);
    let world = fixture.app.world_mut();
    assert_eq!(
        world
            .query::<&FlagEntry>()
            .single(world)
            .unwrap()
            .published
            .as_ref()
            .unwrap()
            .value,
        Value::Boolean(false)
    );
}

#[test]
fn older_audit_pages_append_without_changing_published_or_editable_values() {
    let server = Server::audit_script();
    let mut fixture = Fixture::with_schema(&server, 2);
    fixture.wait_for_request(&server);
    server.release.send(()).unwrap();
    fixture.drain();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Context>(fixture.page)
            .unwrap()
            .audit_before,
        Some(3)
    );
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.page,
        payload: FlagAuditRequest { before: 4 },
    });
    assert!(
        fixture
            .app
            .world()
            .get::<Context>(fixture.page)
            .unwrap()
            .pending
            .is_none()
    );
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.page,
        payload: FlagAuditRequest { before: 3 },
    });
    fixture.wait_for_request(&server);
    server.release.send(()).unwrap();
    fixture.drain();
    let context = fixture.app.world().get::<Context>(fixture.page).unwrap();
    assert_eq!(context.revision, 130);
    assert!(context.audit_before.is_none());
    let world = fixture.app.world_mut();
    let entries = world
        .query::<(&ChildOf, &History)>()
        .iter(world)
        .filter(|(parent, _)| parent.parent() == fixture.page)
        .count();
    assert_eq!(entries, 130);
    let flag = world.query::<&FlagEntry>().single(world).unwrap();
    assert_eq!(flag.published.as_ref().unwrap().value, Value::Boolean(true));
    assert_eq!(flag.desired.value, Value::Boolean(false));
    let draft = world
        .query_filtered::<(&Name, &Revision), With<Draft>>()
        .single(world)
        .unwrap();
    assert_eq!(draft.0.as_str(), "editable");
    assert_eq!(draft.1.0, 1);
}

#[test]
fn an_audit_completion_cannot_cross_a_replaced_credential_source() {
    let server = Server::audit_script();
    let mut fixture = Fixture::with_schema(&server, 2);
    fixture.wait_for_request(&server);
    server.release.send(()).unwrap();
    fixture.drain();
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.page,
        payload: FlagAuditRequest { before: 3 },
    });
    fixture.wait_for_request(&server);
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.endpoint)
        .insert(test_endpoint(
            &server.url,
            "development",
            Some("replacement-credential".into()),
            2,
        ));
    server.release.send(()).unwrap();
    fixture.drain();
    let world = fixture.app.world_mut();
    assert_eq!(world.query::<&History>().iter(world).count(), 128);
    assert_eq!(
        world.get::<Context>(fixture.page).unwrap().error,
        "features-invalid-snapshot"
    );
}

#[test]
fn the_assignments_navigation_intent_selects_its_page_surface() {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::UiIpcPlugin,
        vmux_job::JobsPlugin,
        vmux_flag::RuntimePlugin,
        FeatureHostPlugin,
    ));
    let page = app.world_mut().spawn(Selection::default()).id();
    app.world_mut().trigger(UiEvent {
        page,
        payload: FeatureSelectRequest {
            key: String::new(),
            tab: "assignments".into(),
        },
    });
    assert_eq!(
        app.world().get::<Selection>(page).unwrap().tab,
        "assignments"
    );
}

#[test]
fn the_registered_features_page_permits_its_typed_intents_only_for_its_route() {
    let mut app = App::new();
    app.add_plugins(FeaturesPage::plugin());
    app.update();
    let mut query = app.world_mut().query::<&vmux_api::UiEventPermissions>();
    let permissions = query.iter(app.world()).copied().collect::<Vec<_>>();
    assert!(
        !permissions.is_empty(),
        "the production page plugin must register IPC permissions"
    );
    for event in [
        FeaturesOpenRequest::PERMISSION,
        FeaturesFilterRequest::PERMISSION,
        FeatureSelectRequest::PERMISSION,
        DraftEditRequest::PERMISSION,
        DraftSaveRequest::PERMISSION,
        DraftReviewRequest::PERMISSION,
        DraftPublishRequest::PERMISSION,
        DraftDiscardRequest::PERMISSION,
        DraftConfigurationEditRequest::PERMISSION,
        DraftConfigurationInputRequest::PERMISSION,
        FlagRollbackRequest::PERMISSION,
        FlagAuditRequest::PERMISSION,
        FeatureOverrideRequest::PERMISSION,
        FeatureOverrideInputRequest::PERMISSION,
        FeatureOverrideClearRequest::PERMISSION,
        FeatureAssignmentRetireRequest::PERMISSION,
    ] {
        assert!(
            UiPermissionQuery::new("vmux://features/", event).allowed_by(permissions.iter()),
            "{event}"
        );
        assert!(
            !UiPermissionQuery::new("vmux://settings/", event).allowed_by(permissions.iter()),
            "{event}"
        );
    }
}
