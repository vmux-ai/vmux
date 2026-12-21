use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::tasks::{IoTaskPool, TaskPoolBuilder, futures_lite::future};
use vmux_ecs::EntityTarget;
use vmux_profile::mcp_credentials::McpCredentialAccess;

use super::super::{McpCatalogServer, McpConfiguredServer, McpServerFacts};
use super::*;
use vmux_tool::storage::StoreLease;

struct Fixture {
    app: App,
    store: ToolStore,
    owner: Entity,
    page: Entity,
    server: Entity,
    access: McpCredentialAccess,
    directory: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
        let directory = tempfile::tempdir().unwrap();
        let store = ToolStore::new(
            directory.path().join("config"),
            directory.path().join("home"),
        );
        let profile = vmux_profile::Profile::named("snapshot-contract");
        let credentials = McpCredentials {
            access: McpCredentialAccess::default(),
            storage: McpCredentialStorage::at(
                profile.clone(),
                vmux_profile::ProfilePaths::at(profile, directory.path().to_path_buf()),
            ),
        };
        let access = credentials.access.clone();
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::OperationPlugin,
            vmux_tool::io::ObservationIoPlugin,
            crate::McpRegistryPlugin,
            super::super::McpConnectionPlugin,
        ));
        let owner = app.world_mut().spawn(credentials).id();
        let page = app
            .world_mut()
            .spawn(McpPageState {
                generation: 1,
                owner: Some(owner),
                loading: true,
                ..Default::default()
            })
            .id();
        let server = app
            .world_mut()
            .spawn((
                Name::new("Linear"),
                McpCatalogServer {
                    id: "linear".into(),
                    url: "https://mcp.linear.app/mcp".into(),
                    scopes: Vec::new(),
                    ..Default::default()
                },
                super::super::McpServerClaim::default(),
            ))
            .id();
        app.update();
        Self {
            app,
            store,
            owner,
            page,
            server,
            access,
            directory,
        }
    }

    fn snapshot(&mut self) -> Entity {
        let credentials = self
            .app
            .world()
            .get::<McpCredentials>(self.owner)
            .unwrap()
            .clone();
        let tick = self
            .app
            .world()
            .entity(self.owner)
            .get_ref::<McpCredentials>()
            .unwrap()
            .last_changed();
        self.app
            .world_mut()
            .spawn((
                Operation::bundle("mcp.snapshot").unwrap().running(),
                OperationRetained,
                OperationTarget::new(self.page),
                SnapshotContext {
                    generation: 1,
                    sequence: 1,
                    owner: self.owner,
                    source_tick: tick,
                    result: None,
                },
                auth::Credentials(credentials),
                self.store.clone(),
            ))
            .id()
    }

    fn blocked_read(&mut self, resource: &str) -> (Entity, Entity, Arc<async_lock::Semaphore>) {
        let operation = self.snapshot();
        let server = self
            .app
            .world()
            .get::<McpCatalogServer>(self.server)
            .unwrap();
        let spec = crate::mcp_config::McpServerSpec::from(server);
        let mut config = crate::mcp_config::McpConfigFile::default();
        config.servers.insert(
            server.id.clone(),
            crate::mcp_config::McpServerOverride::Define(spec.clone()),
        );
        crate::mcp_config::McpConfigStore::at(vmux_tool::ToolStoreOps(&self.store).config_dir())
            .write(&config)
            .unwrap();
        let resolved = vec![crate::mcp_config::McpResolvedServer {
            id: server.id.clone(),
            enabled: true,
            spec,
            source: crate::mcp_config::McpConfigScope::Global,
            trusted: true,
            repo_root: None,
            digest: None,
        }];
        let store_lease = vmux_tool::ToolStoreOps(&self.store).lease().unwrap();
        let lease = future::block_on(self.access.transaction()).unwrap();
        self.app.world_mut().entity_mut(operation).insert((
            SnapshotMcp(Ok(resolved)),
            Reading,
            CredentialLease { _lease: lease },
            StoreLease {
                _lease: store_lease,
            },
        ));
        let gate = Arc::new(async_lock::Semaphore::new(0));
        let held = Arc::clone(&gate);
        let resource = resource.to_owned();
        let request = self.read_request();
        let read = self
            .app
            .world_mut()
            .spawn((
                Operation::bundle("mcp.credential.read").unwrap().running(),
                OperationRetained,
                EntityTarget::<SnapshotContext>::new(operation),
                EntityTarget::<McpCatalogServer>::new(self.server),
                request,
                CredentialReadTask(IoTaskPool::get().spawn(async move {
                    let _guard = held.acquire_arc().await;
                    Ok(Some(SecretHandle(McpOauthCredentials {
                        resource,
                        client_secret: Some("test-client-secret".into()),
                        access_token: "test-access-token".into(),
                        refresh_token: Some("test-refresh-token".into()),
                        ..Default::default()
                    })))
                })),
            ))
            .id();
        (operation, read, gate)
    }

    fn read_request(&self) -> CredentialReadRequest {
        let entity = self.app.world().entity(self.server);
        let server = entity.get_ref::<McpCatalogServer>().unwrap();
        CredentialReadRequest {
            id: server.id.clone(),
            source_tick: server.last_changed(),
            storage: self
                .app
                .world()
                .get::<McpCredentials>(self.owner)
                .unwrap()
                .storage
                .clone(),
        }
    }

    fn finish(&mut self, operation: Entity) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.app.world().get::<SnapshotContext>(operation).is_some() {
            self.app.update();
            assert!(Instant::now() < deadline, "snapshot did not drain");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn complete_snapshot_materializes_each_catalog_slot_and_keeps_foreign_configuration() {
    let mut fixture = Fixture::new();
    let first = crate::mcp_config::McpServerSpec::from(
        fixture
            .app
            .world()
            .get::<McpCatalogServer>(fixture.server)
            .unwrap(),
    );
    let foreign = fixture
        .app
        .world_mut()
        .spawn((
            Name::new("Other"),
            McpCatalogServer {
                id: "other".into(),
                url: "https://other.example/mcp".into(),
                scopes: Vec::new(),
                ..Default::default()
            },
            super::super::McpServerClaim::default(),
        ))
        .id();
    let mut config = crate::mcp_config::McpConfigFile::default();
    config.servers.insert(
        "linear".into(),
        crate::mcp_config::McpServerOverride::Define(first.clone()),
    );
    config.servers.insert(
        "other".into(),
        crate::mcp_config::McpServerOverride::Define(first.clone()),
    );
    config.servers.insert(
        "custom".into(),
        crate::mcp_config::McpServerOverride::Define(first),
    );
    crate::mcp_config::McpConfigStore::at(vmux_tool::ToolStoreOps(&fixture.store).config_dir())
        .write(&config)
        .unwrap();
    let mcp_path = vmux_tool::ToolStoreOps(&fixture.store)
        .config_dir()
        .join("mcp.ron");
    let before = std::fs::read(&mcp_path).unwrap();
    let operation = fixture.snapshot();
    fixture
        .app
        .world_mut()
        .entity_mut(operation)
        .insert(SnapshotPaths {
            config_dir: vmux_tool::ToolStoreOps(&fixture.store)
                .config_dir()
                .to_path_buf(),
            profile_dir: fixture.directory.path().join("profile"),
        });
    fixture.finish(operation);
    let first = fixture
        .app
        .world()
        .get::<McpServerFacts>(fixture.server)
        .unwrap();
    assert!(first.owned && first.occupied && first.readable && !first.authenticated);
    let second = fixture.app.world().get::<McpServerFacts>(foreign).unwrap();
    assert!(!second.owned && second.occupied && second.readable && !second.authenticated);
    let extras = fixture
        .app
        .world_mut()
        .query::<(&Name, &McpConfiguredServer)>()
        .iter(fixture.app.world())
        .map(|(name, server)| (name.as_str().to_owned(), server.id.clone()))
        .collect::<Vec<_>>();
    assert_eq!(extras, [("custom".to_owned(), "custom".to_owned())]);
    assert!(
        fixture
            .app
            .world()
            .get::<McpPageState>(fixture.page)
            .unwrap()
            .loaded
    );
    assert!(
        fixture
            .app
            .world()
            .get::<McpObservationVersion>(fixture.owner)
            .is_some_and(|version| version.valid)
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    assert_eq!(std::fs::read(&mcp_path).unwrap(), before);
}

#[test]
fn canceled_manifest_admission_waits_for_storage_drain_and_never_reads_credentials() {
    let mut fixture = Fixture::new();
    let config = crate::mcp_config::McpConfigFile::default();
    crate::mcp_config::McpConfigStore::at(vmux_tool::ToolStoreOps(&fixture.store).config_dir())
        .write(&config)
        .unwrap();
    let mcp_path = vmux_tool::ToolStoreOps(&fixture.store)
        .config_dir()
        .join("mcp.ron");
    let before = std::fs::read(&mcp_path).unwrap();
    let blocker = vmux_tool::ToolStoreOps(&fixture.store).lease().unwrap();
    let operation = fixture.snapshot();
    fixture
        .app
        .world_mut()
        .entity_mut(operation)
        .insert(SnapshotPaths {
            config_dir: vmux_tool::ToolStoreOps(&fixture.store)
                .config_dir()
                .to_path_buf(),
            profile_dir: fixture.directory.path().join("profile"),
        });
    fixture.app.update();
    fixture.app.update();
    fixture
        .app
        .world_mut()
        .entity_mut(operation)
        .insert(OperationState::Canceled);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<OperationRetained>(operation)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::IoTask<StoreLease>>(operation)
            .is_some()
    );
    drop(blocker);
    fixture.finish(operation);
    assert_eq!(std::fs::read(&mcp_path).unwrap(), before);
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    assert_eq!(fixture.access.revision(), 0);
    assert!(
        !fixture
            .app
            .world()
            .get::<McpObservationVersion>(fixture.owner)
            .is_some_and(|version| version.valid)
    );
}

#[test]
fn native_credential_facts_authorize_only_the_owned_https_resource() {
    for (resource, authorized) in [
        ("https://mcp.linear.app/mcp", true),
        ("https://MCP.LINEAR.APP:443/mcp", true),
        ("https://other.example/mcp", false),
        ("http://mcp.linear.app/mcp", false),
    ] {
        let mut fixture = Fixture::new();
        let revision = fixture.access.stable_revision().unwrap();
        let (operation, read, gate) = fixture.blocked_read(resource);
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<McpServerFacts>(fixture.server)
                .is_none()
        );
        assert_eq!(
            fixture
                .access
                .with_revision(revision, || "prepared")
                .unwrap(),
            None
        );
        gate.add_permits(1);
        fixture.finish(operation);
        let facts = fixture
            .app
            .world()
            .get::<McpServerFacts>(fixture.server)
            .unwrap();
        assert!(facts.owned && facts.occupied && facts.readable);
        assert_eq!(facts.authenticated, authorized);
        assert!(fixture.app.world().get_entity(read).is_err());
        assert!(
            fixture
                .app
                .world()
                .get::<OperationRetained>(operation)
                .is_none()
        );
        assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
        assert_eq!(
            fixture.access.with_revision(revision, || "stale").unwrap(),
            None
        );
        let revision = fixture.access.stable_revision().unwrap();
        assert_eq!(
            fixture
                .access
                .with_revision(revision, || "reprepared")
                .unwrap(),
            Some("reprepared")
        );
    }
}

#[test]
fn retired_sources_and_generations_keep_jobs_and_leases_until_late_delivery_drains() {
    for retirement in [
        "owner",
        "same-owner",
        "page",
        "cancel",
        "sequence",
        "catalog",
        "catalog-add",
        "catalog-remove",
        "page-remove",
    ] {
        let mut fixture = Fixture::new();
        let (operation, read, gate) = fixture.blocked_read("https://mcp.linear.app/mcp");
        let before = std::fs::read(
            vmux_tool::ToolStoreOps(&fixture.store)
                .config_dir()
                .join("mcp.ron"),
        )
        .unwrap();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.server)
            .insert(McpServerFacts {
                occupied: true,
                owned: false,
                authenticated: false,
                readable: false,
                account: None,
            });
        match retirement {
            "owner" => {
                fixture.app.world_mut().despawn(fixture.owner);
            }
            "same-owner" => {
                let credentials = McpCredentials {
                    access: McpCredentialAccess::default(),
                    storage: McpCredentialStorage::at(
                        vmux_profile::Profile::named("replacement"),
                        vmux_profile::ProfilePaths::at(
                            vmux_profile::Profile::named("replacement"),
                            fixture.directory.path().to_path_buf(),
                        ),
                    ),
                };
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.owner)
                    .insert(credentials);
            }
            "page" => {
                fixture
                    .app
                    .world_mut()
                    .get_mut::<McpPageState>(fixture.page)
                    .unwrap()
                    .generation = 2;
            }
            "cancel" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(operation)
                    .insert(OperationState::Canceled);
            }
            "sequence" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.owner)
                    .insert(McpObservationVersion {
                        next: 2,
                        current: 2,
                        valid: false,
                        source_tick: None,
                    });
            }
            "catalog-add" => {
                fixture.app.world_mut().spawn(McpCatalogServer {
                    id: "additional".into(),
                    url: "https://additional.example/mcp".into(),
                    scopes: Vec::new(),
                    ..Default::default()
                });
            }
            "catalog-remove" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.server)
                    .remove::<McpCatalogServer>();
            }
            "page-remove" => {
                fixture.app.world_mut().despawn(fixture.page);
            }
            "catalog" => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.server)
                    .insert(McpCatalogServer {
                        id: "replacement".into(),
                        url: "https://other.example/mcp".into(),
                        scopes: Vec::new(),
                        ..Default::default()
                    });
            }
            _ => unreachable!(),
        }
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<CredentialReadTask>(read)
                .is_some(),
            "{retirement}"
        );
        assert!(
            fixture
                .app
                .world()
                .get::<OperationRetained>(operation)
                .is_some(),
            "{retirement}"
        );
        assert!(
            fixture.app.world().get::<StoreLease>(operation).is_some(),
            "{retirement}"
        );
        assert!(
            fixture
                .access
                .with_revision(fixture.access.revision(), || ())
                .unwrap()
                .is_none()
        );
        gate.add_permits(1);
        fixture.finish(operation);
        let facts = fixture
            .app
            .world()
            .get::<McpServerFacts>(fixture.server)
            .unwrap();
        assert!(
            !facts.owned && !facts.authenticated && !facts.readable,
            "{retirement}"
        );
        assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
        assert!(fixture.access.stable_revision().unwrap().is_multiple_of(2));
        assert_eq!(
            std::fs::read(
                vmux_tool::ToolStoreOps(&fixture.store)
                    .config_dir()
                    .join("mcp.ron")
            )
            .unwrap(),
            before
        );
        assert!(
            !fixture
                .app
                .world()
                .get::<McpObservationVersion>(fixture.owner)
                .is_some_and(|version| version.valid)
        );
        if retirement == "page" {
            let state = fixture
                .app
                .world()
                .get::<McpPageState>(fixture.page)
                .unwrap();
            assert_eq!(state.generation, 2);
            assert!(state.loading);
        }
    }
}

#[test]
fn canceled_queued_credentials_never_start_native_storage() {
    let mut fixture = Fixture::new();
    let operation = fixture.snapshot();
    let lease = future::block_on(fixture.access.transaction()).unwrap();
    fixture.app.world_mut().entity_mut(operation).insert((
        SnapshotMcp(Ok(Vec::new())),
        Reading,
        OperationState::Canceled,
        CredentialLease { _lease: lease },
        StoreLease {
            _lease: vmux_tool::ToolStoreOps(&fixture.store).lease().unwrap(),
        },
    ));
    let request = fixture.read_request();
    let read = fixture
        .app
        .world_mut()
        .spawn((
            Operation::bundle("mcp.credential.read").unwrap().running(),
            OperationRetained,
            EntityTarget::<SnapshotContext>::new(operation),
            EntityTarget::<McpCatalogServer>::new(fixture.server),
            request,
        ))
        .id();
    fixture.finish(operation);
    assert!(fixture.app.world().get_entity(read).is_err());
    assert!(
        !vmux_tool::ToolStoreOps(&fixture.store)
            .manifest_path()
            .exists()
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    assert!(
        !fixture
            .app
            .world()
            .get::<McpObservationVersion>(fixture.owner)
            .is_some_and(|version| version.valid)
    );
}

#[test]
fn snapshot_from_an_old_profile_cannot_replace_current_global_observations() {
    let mut fixture = Fixture::new();
    let (operation, _, gate) = fixture.blocked_read("https://mcp.linear.app/mcp");
    let old = fixture
        .app
        .world()
        .get::<McpCredentials>(fixture.owner)
        .unwrap()
        .clone();
    fixture.app.world_mut().despawn(fixture.owner);
    let current = fixture.app.world_mut().spawn(old).id();
    let tick = fixture
        .app
        .world()
        .entity(current)
        .get_ref::<McpCredentials>()
        .unwrap()
        .last_changed();
    fixture
        .app
        .world_mut()
        .entity_mut(current)
        .insert(McpObservationVersion {
            next: 2,
            current: 2,
            source_tick: Some(tick),
            valid: true,
        });
    gate.add_permits(1);
    fixture.finish(operation);
    let version = fixture
        .app
        .world()
        .get::<McpObservationVersion>(current)
        .unwrap();
    assert_eq!(version.current, 2);
    assert!(version.valid);
    assert!(
        !fixture
            .app
            .world()
            .get::<McpPageState>(fixture.page)
            .unwrap()
            .loading
    );
}

#[test]
fn failed_manifest_read_drains_without_credential_io_or_authorization() {
    let mut fixture = Fixture::new();
    let config_dir = vmux_tool::ToolStoreOps(&fixture.store)
        .config_dir()
        .to_path_buf();
    std::fs::create_dir_all(&config_dir).unwrap();
    let mcp_path = vmux_tool::ToolStoreOps(&fixture.store)
        .config_dir()
        .join("mcp.ron");
    std::fs::write(&mcp_path, "(version: 999)\n").unwrap();
    let operation = fixture.snapshot();
    fixture
        .app
        .world_mut()
        .entity_mut(operation)
        .insert(SnapshotPaths {
            config_dir,
            profile_dir: fixture.directory.path().join("profile"),
        });
    fixture.finish(operation);
    assert!(
        !fixture
            .app
            .world()
            .get::<McpObservationVersion>(fixture.owner)
            .is_some_and(|version| version.valid)
    );
    assert!(
        fixture
            .app
            .world()
            .get::<McpServerFacts>(fixture.server)
            .is_none()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<CredentialLease>(operation)
            .is_none()
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    assert_eq!(
        std::fs::read_to_string(&mcp_path).unwrap(),
        "(version: 999)\n"
    );
    assert_eq!(fixture.access.revision(), 0);
}

#[test]
fn profile_replacement_while_waiting_for_a_credential_lease_drains_the_accepted_acquisition() {
    let mut fixture = Fixture::new();
    let blocker = future::block_on(fixture.access.transaction()).unwrap();
    let operation = fixture.snapshot();
    fixture.app.world_mut().entity_mut(operation).insert((
        SnapshotMcp(Ok(Vec::new())),
        StoreLease {
            _lease: vmux_tool::ToolStoreOps(&fixture.store).lease().unwrap(),
        },
    ));
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<CredentialLeaseTask>(operation)
            .is_some()
    );
    fixture.app.world_mut().despawn(fixture.owner);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<CredentialLeaseTask>(operation)
            .is_some()
    );
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_none());
    drop(blocker);
    fixture.finish(operation);
    assert!(vmux_tool::ToolStoreOps(&fixture.store).lease().is_some());
    assert!(fixture.access.stable_revision().unwrap().is_multiple_of(2));
    assert!(
        !fixture
            .app
            .world()
            .get::<McpObservationVersion>(fixture.owner)
            .is_some_and(|version| version.valid)
    );
}
