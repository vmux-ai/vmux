use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
#[cfg(feature = "http")]
use std::sync::mpsc::{self, Receiver, SyncSender};
#[cfg(feature = "http")]
use std::task::{Wake, Waker};
use std::thread;
use std::time::{Duration, Instant};
#[cfg(feature = "http")]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(feature = "http")]
use super::reclaim::Clear;
use super::*;
use crate::flag::{
    Class, Configuration, Context, Decision, Declaration, Lifecycle, OfflinePolicy, Source, Value,
    ValueType,
};
#[cfg(feature = "http")]
use crate::http::{
    Credential, CredentialSource, Endpoint, HttpPlugin, RequireAuthorization, tests::Server,
};
use crate::snapshot::Document;
use crate::{Current, Definition, FlagDeclarations, Generation, Receive, Tick};
#[cfg(feature = "http")]
use io::{Write, WriteOutcome, tests::run_blocking};
#[cfg(feature = "http")]
use vmux_api::control::{ControlLease, ControlToken};
#[cfg(feature = "http")]
use vmux_test::ReceivedMockHttpRequest;

fn fixture_declarations() -> Vec<Declaration> {
    vec![
        Declaration {
            key: "normal".into(),
            value_type: ValueType::Boolean,
            class: Class::Release,
            default: Value::Boolean(false),
            owner: String::new(),
            description: String::new(),
            requires: Vec::new(),
            expiry: None,
            lifecycle: Lifecycle::Permanent,
            offline: OfflinePolicy::Default,
        },
        Declaration {
            key: "remote.live".into(),
            value_type: ValueType::Boolean,
            class: Class::Release,
            default: Value::Boolean(true),
            owner: String::new(),
            description: String::new(),
            requires: Vec::new(),
            expiry: None,
            lifecycle: Lifecycle::Permanent,
            offline: OfflinePolicy::RetainOff,
        },
        Declaration {
            key: "retained.default-off".into(),
            value_type: ValueType::Boolean,
            class: Class::Operational,
            default: Value::Boolean(false),
            owner: String::new(),
            description: String::new(),
            requires: Vec::new(),
            expiry: None,
            lifecycle: Lifecycle::Permanent,
            offline: OfflinePolicy::RetainOff,
        },
    ]
}

struct Fixture {
    app: App,
    store: Entity,
    provider: Entity,
    normal: Entity,
    live: Entity,
}

#[cfg(feature = "http")]
struct Notify(SyncSender<()>);

#[cfg(feature = "http")]
impl Wake for Notify {
    fn wake(self: Arc<Self>) {
        let _ = self.0.try_send(());
    }
    fn wake_by_ref(self: &Arc<Self>) {
        let _ = self.0.try_send(());
    }
}

impl Fixture {
    #[cfg(feature = "http")]
    fn wakes(&mut self) -> Receiver<()> {
        let (send, receive) = mpsc::sync_channel(16);
        self.app
            .insert_resource(vmux_ecs::JobWake(Waker::from(Arc::new(Notify(send)))));
        receive
    }

    fn idle(&mut self) {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let mut saves = self
                .app
                .world_mut()
                .query_filtered::<Entity, Or<(With<Save>, With<Disable>)>>();
            #[cfg(feature = "http")]
            let clearing = self
                .app
                .world_mut()
                .query_filtered::<Entity, With<Clear>>()
                .iter(self.app.world())
                .next()
                .is_some();
            #[cfg(not(feature = "http"))]
            let clearing = false;
            if !clearing
                && self.app.world().get::<Writing>(self.store).is_none()
                && saves.iter(self.app.world()).next().is_none()
            {
                return;
            }
            assert!(Instant::now() < until, "cache transactions did not drain");
            thread::sleep(Duration::from_millis(1));
        }
    }
    fn new(path: &Path, identity: &str) -> Self {
        let mut app = App::new();
        app.add_plugins((vmux_job::JobsPlugin, crate::RuntimePlugin, CachePlugin));
        let declarations = fixture_declarations();
        let source = app
            .world_mut()
            .spawn(FlagDeclarations(declarations.clone()))
            .id();
        let scope = app
            .world_mut()
            .spawn((Name::new("Installation flags"), Context::from("device-a")))
            .id();
        let store = app
            .world_mut()
            .spawn((
                Name::new("Feature cache"),
                Store,
                Location(path.to_path_buf()),
            ))
            .id();
        let provider = app
            .world_mut()
            .spawn((
                crate::ProviderBundle::from("production"),
                Binding {
                    store,
                    identity: identity.into(),
                    installation: "device-a".into(),
                },
            ))
            .id();
        let normal = app
            .world_mut()
            .spawn((
                Definition {
                    source,
                    index: 0,
                    scope,
                },
                Name::new(declarations[0].key.clone()),
                ChildOf(provider),
            ))
            .id();
        let live = app
            .world_mut()
            .spawn((
                Definition {
                    source,
                    index: 1,
                    scope,
                },
                Name::new(declarations[1].key.clone()),
                ChildOf(provider),
            ))
            .id();
        app.world_mut().write_message(Tick(1000));
        Self {
            app,
            store,
            provider,
            normal,
            live,
        }
    }

    fn ready(&mut self) -> Result<(), String> {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            if self.app.world().get::<Ready>(self.store).is_some() {
                return Ok(());
            }
            if let Some(failure) = self.app.world().get::<StoreFailure>(self.store) {
                return Err(failure.0.clone());
            }
            assert!(Instant::now() < until, "cache restoration did not finish");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn save(&mut self, identity: &str, revision: u64, enabled: bool) -> Accepted {
        self.app.world_mut().write_message(SaveSnapshot {
            store: self.store,
            identity: identity.into(),
            document: Self::document(revision, enabled),
        });
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            if let Some(accepted) = self
                .app
                .world_mut()
                .resource_mut::<Messages<Accepted>>()
                .drain()
                .next()
            {
                return accepted;
            }
            assert!(Instant::now() < until, "cache write was not acknowledged");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn document(revision: u64, enabled: bool) -> Document {
        Document {
            schema_version: 1,
            environment: "production".into(),
            revision,
            issued_at: 1000,
            valid_until: 1100,
            flags: BTreeMap::from([("normal".into(), Configuration::from(enabled))]),
        }
    }

    #[cfg(feature = "http")]
    fn disable(&mut self, revision: u64) {
        let generation = self.app.world().get::<Generation>(self.provider).unwrap().0;
        self.app.world_mut().write_message(Receive {
            receipt: None,
            provider: self.provider,
            generation,
            source: Source::Cloud,
            document: Document {
                schema_version: 1,
                environment: "production".into(),
                revision,
                issued_at: 1000,
                valid_until: 1100,
                flags: BTreeMap::from([("remote.live".into(), Configuration::from(false))]),
            },
        });
        self.idle();
        assert!(!self.app.world().get::<Current>(self.live).unwrap().0);
    }

    #[cfg(feature = "http")]
    fn authenticate(&mut self, revision: u64) -> Server {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let body = serde_json::to_string(&Document {
            schema_version: 1,
            environment: "production".into(),
            revision,
            issued_at: now,
            valid_until: now + 600,
            flags: BTreeMap::from([("remote.live".into(), Configuration::from(true))]),
        })
        .unwrap();
        let server = Server::new(vec![Server::reply(200, &body, "\"clear\"")]);
        let credential = self
            .app
            .world_mut()
            .spawn((
                Name::new("Control credential"),
                Credential::try_from(ControlLease {
                    token: ControlToken::try_from("cache-test-credential".to_string()).unwrap(),
                    account_id: Uuid::new_v4(),
                    device_id: Uuid::new_v4(),
                    workspace_id: Uuid::new_v4(),
                    environment: "production".into(),
                    expires_at: now + 600,
                })
                .unwrap(),
            ))
            .id();
        self.app
            .add_plugins((crate::clock::ClockPlugin, HttpPlugin));
        self.app.world_mut().entity_mut(self.provider).insert((
            Endpoint::try_from(server.url.as_str()).unwrap(),
            CredentialSource(credential),
            RequireAuthorization,
        ));
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            if self
                .app
                .world()
                .get::<crate::http::Authentication>(self.provider)
                .is_some()
            {
                break;
            }
            assert!(
                Instant::now() < until,
                "authenticated HTTP snapshot did not arrive"
            );
            thread::sleep(Duration::from_millis(1));
        }
        let request =
            ReceivedMockHttpRequest::try_from((server.requests(), Duration::from_secs(1)))
                .unwrap()
                .0;
        assert!(
            request
                .to_lowercase()
                .contains("authorization: bearer cache-test-credential\r\n")
        );
        server
    }

    #[cfg(feature = "http")]
    fn planned_clear(&mut self) {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            let world = self.app.world_mut();
            if world
                .query_filtered::<Entity, (With<Clear>, With<Plan>)>()
                .iter(world)
                .next()
                .is_some()
            {
                return;
            }
            assert!(Instant::now() < until, "authorized clear was not prepared");
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(feature = "http")]
#[test]
fn authenticated_newer_on_is_durable_before_reopening_and_survives_offline_restart() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    {
        let mut fixture = Fixture::new(&path, "account-a");
        fixture.ready().unwrap();
        fixture.disable(6);
        let _server = fixture.authenticate(7);
        assert!(!fixture.app.world().get::<Current>(fixture.live).unwrap().0);
        assert!(
            fixture
                .app
                .world()
                .resource::<Messages<RetentionCleared>>()
                .is_empty()
        );
        fixture.idle();
        assert!(fixture.app.world().get::<Current>(fixture.live).unwrap().0);
        let receipt = fixture
            .app
            .world_mut()
            .resource_mut::<Messages<RetentionCleared>>()
            .drain()
            .next()
            .unwrap();
        assert_eq!(receipt.revision, 7);
        let persisted = Envelope::try_from(fs::read(&path).unwrap().as_slice()).unwrap();
        assert!(persisted.retained.is_empty());
        assert_eq!(persisted.snapshots[0].document.revision, 7);
    }
    let mut restored = Fixture::new(&path, "account-b");
    restored.app.world_mut().write_message(Tick(u64::MAX - 100));
    restored.ready().unwrap();
    assert!(
        restored
            .app
            .world()
            .get::<Current>(restored.live)
            .unwrap()
            .0
    );
}

#[cfg(feature = "http")]
#[test]
fn changed_context_cancels_a_queued_clear_without_replacing_the_retained_disable() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    let mut fixture = Fixture::new(&path, "account-a");
    fixture.ready().unwrap();
    fixture.disable(6);
    let _server = fixture.authenticate(7);
    fixture.planned_clear();
    let writer = fixture
        .app
        .world()
        .get::<Handle>(fixture.store)
        .unwrap()
        .0
        .clone();
    let pause = writer.pause();
    fixture.app.update();
    let scope = fixture
        .app
        .world()
        .get::<Definition>(fixture.live)
        .unwrap()
        .scope;
    fixture
        .app
        .world_mut()
        .get_mut::<Context>(scope)
        .unwrap()
        .generation += 1;
    fixture.app.update();
    drop(pause);
    fixture.idle();
    assert!(!fixture.app.world().get::<Current>(fixture.live).unwrap().0);
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<RetentionCleared>>()
            .is_empty()
    );
    let persisted = Envelope::try_from(fs::read(path).unwrap().as_slice()).unwrap();
    assert_eq!(persisted.retained[0].revision, 6);
}

#[cfg(feature = "http")]
#[test]
fn pending_clear_restart_keeps_off_before_authority_loss_can_be_repaired() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    let interrupted = directory.path().join("interrupted.json");
    let mut fixture = Fixture::new(&path, "account-a");
    fixture.ready().unwrap();
    fixture.disable(6);
    let _server = fixture.authenticate(7);
    fixture.planned_clear();
    let world = fixture.app.world_mut();
    let (io, request, running) = world
        .query::<(
            Entity,
            &Write,
            Option<&vmux_job::WorkerTaskRunning<WriteOutcome>>,
        )>()
        .single(world)
        .unwrap();
    assert!(
        running.is_none(),
        "crash fixture must precede native job adoption"
    );
    let request = request.clone();
    world.entity_mut(io).remove::<Write>();
    let result = run_blocking::<_, WriteOutcome>(request).0.unwrap();
    assert!(result.error.is_none(), "real pending-journal write failed");
    let bytes = fs::read(&path).unwrap();
    let persisted = Envelope::try_from(bytes.as_slice()).unwrap();
    assert!(!persisted.clear.as_ref().unwrap().admitted);
    assert_eq!(persisted.retained[0].revision, 6);
    fs::write(&interrupted, bytes).unwrap();
    drop(fixture);
    let mut restored = Fixture::new(&interrupted, "account-b");
    restored.app.world_mut().write_message(Tick(u64::MAX - 100));
    restored.ready().unwrap();
    let world = restored.app.world_mut();
    *world
        .query::<&mut crate::OverridePolicy>()
        .single_mut(world)
        .unwrap() = crate::OverridePolicy::DEVELOPMENT;
    restored
        .app
        .world_mut()
        .entity_mut(restored.live)
        .insert(crate::DevelopmentOverride(Value::Boolean(true)));
    restored.app.update();
    assert!(
        !restored
            .app
            .world()
            .get::<Current>(restored.live)
            .unwrap()
            .0
    );
}

#[cfg(feature = "http")]
#[test]
fn a_newer_off_during_clear_stays_closed_and_keeps_the_newest_durable_disable() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    let mut fixture = Fixture::new(&path, "account-a");
    fixture.ready().unwrap();
    fixture.disable(6);
    let _server = fixture.authenticate(7);
    fixture.planned_clear();
    let writer = fixture
        .app
        .world()
        .get::<Handle>(fixture.store)
        .unwrap()
        .0
        .clone();
    let pause = writer.pause();
    fixture.app.update();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let generation = fixture
        .app
        .world()
        .get::<Generation>(fixture.provider)
        .unwrap()
        .0;
    fixture.app.world_mut().write_message(Receive {
        receipt: None,
        provider: fixture.provider,
        generation,
        source: Source::Cloud,
        document: Document {
            schema_version: 1,
            environment: "production".into(),
            revision: 8,
            issued_at: now,
            valid_until: now + 600,
            flags: BTreeMap::from([("remote.live".into(), Configuration::from(false))]),
        },
    });
    fixture.app.update();
    assert!(!fixture.app.world().get::<Current>(fixture.live).unwrap().0);
    drop(pause);
    fixture.idle();
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<RetentionCleared>>()
            .is_empty()
    );
    assert_eq!(
        Envelope::try_from(fs::read(&path).unwrap().as_slice())
            .unwrap()
            .retained[0]
            .revision,
        8
    );
}

#[cfg(feature = "http")]
#[test]
fn failed_clear_wakes_for_same_operation_retry_and_never_acknowledges_uncertain_bytes() {
    for uncertain in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("flags.json");
        let mut fixture = Fixture::new(&path, "account-a");
        fixture.ready().unwrap();
        fixture.disable(6);
        let _server = fixture.authenticate(7);
        fixture.planned_clear();
        let wake = fixture.wakes();
        let world = fixture.app.world_mut();
        let (io, request, owner) = world
            .query::<(Entity, &Write, &ChildOf)>()
            .single(world)
            .unwrap();
        let operation = world.get::<Plan>(owner.parent()).unwrap().operation;
        let mut request = request.clone();
        request.fail_directory_sync = uncertain;
        request.fail_before_replacement = !uncertain;
        world.entity_mut(io).insert(request);
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            fixture.app.update();
            let world = fixture.app.world_mut();
            if world
                .query_filtered::<Entity, With<WriteFailure>>()
                .iter(world)
                .next()
                .is_some()
            {
                break;
            }
            assert!(
                Instant::now() < until,
                "injected native write failure did not arrive"
            );
            thread::sleep(Duration::from_millis(1));
        }
        assert!(!fixture.app.world().get::<Current>(fixture.live).unwrap().0);
        assert!(
            fixture
                .app
                .world()
                .resource::<Messages<RetentionCleared>>()
                .is_empty()
        );
        assert!(
            !Envelope::try_from(fs::read(&path).unwrap().as_slice())
                .unwrap()
                .retained
                .is_empty()
        );
        if !uncertain {
            while wake.try_recv().is_ok() {}
        }
        wake.recv_timeout(Duration::from_secs(2))
            .expect("native confirmation or retry must wake an idle host");
        fixture.idle();
        let receipt = fixture
            .app
            .world_mut()
            .resource_mut::<Messages<RetentionCleared>>()
            .drain()
            .next()
            .unwrap();
        assert_eq!(receipt.operation, operation);
        assert!(fixture.app.world().get::<Current>(fixture.live).unwrap().0);
        assert!(
            Envelope::try_from(fs::read(path).unwrap().as_slice())
                .unwrap()
                .retained
                .is_empty()
        );
    }
}

#[cfg(feature = "http")]
#[test]
fn an_authenticated_snapshot_for_another_account_cannot_clear_retention() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    let mut fixture = Fixture::new(&path, "account-a");
    fixture.ready().unwrap();
    fixture.disable(6);
    let scope = fixture
        .app
        .world()
        .get::<Definition>(fixture.live)
        .unwrap()
        .scope;
    fixture
        .app
        .world_mut()
        .get_mut::<Context>(scope)
        .unwrap()
        .attributes
        .insert(
            crate::flag::Attribute::Account,
            Value::String(Uuid::from_u128(1).to_string()),
        );
    let _server = fixture.authenticate(7);
    fixture.idle();
    assert!(!fixture.app.world().get::<Current>(fixture.live).unwrap().0);
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<RetentionCleared>>()
            .is_empty()
    );
    assert_eq!(
        Envelope::try_from(fs::read(path).unwrap().as_slice())
            .unwrap()
            .retained[0]
            .revision,
        6
    );
}

#[test]
fn snapshot_restart_restores_only_the_selected_identity_and_preserves_the_lease() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    {
        let mut writer = Fixture::new(&path, "account-a");
        writer.ready().unwrap();
        let receipt = writer.save("account-a", 7, true);
        let envelope = Envelope::try_from(fs::read(&path).unwrap().as_slice()).unwrap();
        assert_eq!(envelope.operation, Some(receipt.operation));
        assert_eq!(envelope.sequence, receipt.sequence);
    }
    {
        let mut other = Fixture::new(&path, "account-b");
        other.ready().unwrap();
        assert!(!other.app.world().get::<Current>(other.normal).unwrap().0);
    }
    let mut restored = Fixture::new(&path, "account-a");
    restored.ready().unwrap();
    assert!(
        restored
            .app
            .world()
            .get::<Current>(restored.normal)
            .unwrap()
            .0
    );
    assert_eq!(
        restored
            .app
            .world()
            .get::<Decision<bool>>(restored.normal)
            .unwrap()
            .details
            .source,
        Source::Cache
    );
    restored.app.world_mut().write_message(Tick(1100));
    restored.app.update();
    assert!(
        !restored
            .app
            .world()
            .get::<Current>(restored.normal)
            .unwrap()
            .0
    );
}

#[test]
fn expired_snapshot_and_changed_identity_do_not_clear_a_durable_disable() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    let mut document = Fixture::document(3, true);
    document.issued_at = 900;
    document.valid_until = 950;
    let envelope = Envelope {
        schema_version: 1,
        sequence: 1,
        operation: Some(Uuid::new_v4()),
        snapshots: vec![SavedSnapshot {
            identity: "account-a".into(),
            document,
        }],
        retained: vec![OffRecord {
            environment: "production".into(),
            installation: "device-a".into(),
            flag: "remote.live".into(),
            revision: 4,
        }],
        assignments: Vec::new(),
        clear: None,
    };
    fs::write(&path, Vec::<u8>::try_from(&envelope).unwrap()).unwrap();
    let mut fixture = Fixture::new(&path, "account-b");
    fixture.ready().unwrap();
    assert!(!fixture.app.world().get::<Current>(fixture.live).unwrap().0);
    let generation = fixture
        .app
        .world()
        .get::<Generation>(fixture.provider)
        .unwrap()
        .0;
    fixture.app.world_mut().write_message(Receive {
        receipt: None,
        provider: fixture.provider,
        generation,
        source: Source::Cloud,
        document: Document {
            schema_version: 1,
            environment: "production".into(),
            revision: 9,
            issued_at: 1000,
            valid_until: 1100,
            flags: BTreeMap::from([("remote.live".into(), Configuration::from(true))]),
        },
    });
    fixture.app.update();
    assert!(!fixture.app.world().get::<Current>(fixture.live).unwrap().0);
    fixture.app.world_mut().write_message(Tick(1200));
    fixture.app.update();
    assert!(!fixture.app.world().get::<Current>(fixture.live).unwrap().0);
}

#[test]
fn corrupt_or_newer_cache_is_preserved_and_retention_fails_closed() {
    for bytes in [b"corrupt cache".to_vec(), b"{\"schema_version\":3,\"sequence\":0,\"operation\":null,\"snapshots\":[],\"retained\":[]}".to_vec()] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("flags.json");
        fs::write(&path, &bytes).unwrap();
        let mut fixture = Fixture::new(&path, "anonymous");
        assert!(fixture.ready().is_err());
        fixture.app.update();
        assert!(!fixture.app.world().get::<Current>(fixture.live).unwrap().0);
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn a_competing_cache_writer_cannot_replace_a_live_writer() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    let mut first = Fixture::new(&path, "anonymous");
    first.ready().unwrap();
    let mut second = Fixture::new(&path, "anonymous");
    assert!(second.ready().is_err());
    first.save("anonymous", 1, false);
    assert_eq!(
        Envelope::try_from(fs::read(path).unwrap().as_slice())
            .unwrap()
            .sequence,
        1
    );
}

#[test]
fn a_type_error_default_false_cannot_be_saved_as_a_cloud_disable() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    let mut fixture = Fixture::new(&path, "account-a");
    let source = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<FlagDeclarations>>()
        .single(fixture.app.world())
        .unwrap();
    let scope = fixture
        .app
        .world()
        .get::<Definition>(fixture.live)
        .unwrap()
        .scope;
    let declarations = fixture_declarations();
    let declaration = &declarations[2];
    let evaluation = fixture
        .app
        .world_mut()
        .spawn((
            Definition {
                source,
                index: 2,
                scope,
            },
            Name::new(declaration.key.clone()),
            ChildOf(fixture.provider),
        ))
        .id();
    fixture.ready().unwrap();
    let generation = fixture
        .app
        .world()
        .get::<Generation>(fixture.provider)
        .unwrap()
        .0;
    fixture.app.world_mut().write_message(Receive {
        receipt: None,
        provider: fixture.provider,
        generation,
        source: Source::Cloud,
        document: Document {
            schema_version: 2,
            environment: "production".into(),
            revision: 1,
            issued_at: 1000,
            valid_until: 1100,
            flags: BTreeMap::from([(
                "retained.default-off".into(),
                Configuration::from(Value::String("malformed boolean".into())),
            )]),
        },
    });
    fixture.idle();
    let decision = fixture
        .app
        .world()
        .get::<Decision<Value>>(evaluation)
        .unwrap();
    assert_eq!(decision.value, Value::Boolean(false));
    assert_eq!(decision.details.source, Source::Default);
    let mut records = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<Retained>>();
    assert_eq!(records.iter(fixture.app.world()).count(), 0);
    let envelope = Envelope::try_from(fs::read(&path).unwrap().as_slice()).unwrap();
    assert!(envelope.retained.is_empty());
}

#[test]
fn accepted_cloud_off_closes_immediately_and_survives_expired_offline_restart() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("flags.json");
    {
        let mut fixture = Fixture::new(&path, "account-a");
        fixture.ready().unwrap();
        assert!(fixture.app.world().get::<Current>(fixture.live).unwrap().0);
        let generation = fixture
            .app
            .world()
            .get::<Generation>(fixture.provider)
            .unwrap()
            .0;
        fixture.app.world_mut().write_message(Receive {
            receipt: None,
            provider: fixture.provider,
            generation,
            source: Source::Cloud,
            document: Document {
                schema_version: 1,
                environment: "production".into(),
                revision: 6,
                issued_at: 1000,
                valid_until: 1100,
                flags: BTreeMap::from([("remote.live".into(), Configuration::from(false))]),
            },
        });
        fixture.app.update();
        assert!(!fixture.app.world().get::<Current>(fixture.live).unwrap().0);
        assert!(
            fixture
                .app
                .world()
                .resource::<Messages<RetentionAccepted>>()
                .is_empty()
        );
        let until = Instant::now() + Duration::from_secs(5);
        let receipt = loop {
            fixture.app.update();
            if let Some(receipt) = fixture
                .app
                .world_mut()
                .resource_mut::<Messages<RetentionAccepted>>()
                .drain()
                .next()
            {
                break receipt;
            }
            assert!(
                Instant::now() < until,
                "durable disable was not acknowledged"
            );
            thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(receipt.evaluation, fixture.live);
        let persisted = Envelope::try_from(fs::read(&path).unwrap().as_slice()).unwrap();
        assert_eq!(persisted.retained[0].revision, 6);
        fixture.idle();
    }
    let mut restored = Fixture::new(&path, "account-b");
    restored.app.world_mut().write_message(Tick(1200));
    restored.ready().unwrap();
    assert!(
        !restored
            .app
            .world()
            .get::<Current>(restored.live)
            .unwrap()
            .0
    );
    let generation = restored
        .app
        .world()
        .get::<Generation>(restored.provider)
        .unwrap()
        .0;
    restored.app.world_mut().write_message(Receive {
        receipt: None,
        provider: restored.provider,
        generation,
        source: Source::Cloud,
        document: Document {
            schema_version: 1,
            environment: "production".into(),
            revision: 7,
            issued_at: 1200,
            valid_until: 1300,
            flags: BTreeMap::from([("remote.live".into(), Configuration::from(true))]),
        },
    });
    restored.app.update();
    assert!(
        !restored
            .app
            .world()
            .get::<Current>(restored.live)
            .unwrap()
            .0
    );
}
