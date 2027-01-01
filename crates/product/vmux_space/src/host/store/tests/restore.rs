use std::collections::HashSet;
use std::fs;
use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_asset::AssetPlugin;
use bevy_reflect::PartialReflect;
use bevy_reflect::prelude::*;
use bevy_world_serialization::{DynamicEntity, DynamicWorld};
use vmux_api::session::Message;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_contract::layout::pane::PaneId;
use vmux_contract::layout::space::SpaceId;
use vmux_contract::session::{ConversationEvent, MessageContent, Session, SessionId};
use vmux_contract::store::{WorkspaceRestoreValidator, WorkspaceStoredPlugin};
use vmux_ecs::time;
use vmux_ecs::{CreatedAt, PrimitivesPlugin};
use vmux_path::AtomicPublication;

use super::super::hydration::{StoreFiles, WorkspaceLoaded};
use super::super::recovery::WorkspaceLoad;
use super::super::schema::STORE_SCHEMA_VERSION;
use super::super::*;
use super::{HomeEnvGuard, WorkspaceSaveFixture, store_body_with_key, test_settings};

struct WorkspaceRestoreFixture {
    app: App,
    store: Entity,
    path: PathBuf,
    _home: HomeEnvGuard,
}

impl WorkspaceRestoreFixture {
    fn live_entities(&self) -> HashSet<Entity> {
        let mut entities = HashSet::new();
        for archetype in self.app.world().archetypes().iter() {
            for entity in archetype.entities() {
                entities.insert(entity.id());
            }
        }
        entities
    }

    fn new(name: &str) -> Self {
        let home = HomeEnvGuard::use_temp_home(name);
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            AssetPlugin::default(),
            PrimitivesPlugin,
            WorkspaceStorePlugin,
            WorkspaceStoredPlugin::<SpaceId>::default(),
            WorkspaceStoredPlugin::<PaneId>::default(),
            WorkspaceStoredPlugin::<SessionId>::default(),
        ));
        app.world_mut().spawn(WorkspaceRestoreValidator::from((
            PhantomData::<SpaceId>,
            "Space ID",
        )));
        app.world_mut().spawn(WorkspaceRestoreValidator::from((
            PhantomData::<PaneId>,
            "Pane ID",
        )));
        app.world_mut().spawn(WorkspaceRestoreValidator::from((
            PhantomData::<SessionId>,
            "Session ID",
        )));
        app.update();
        let store = app
            .world_mut()
            .query_filtered::<Entity, With<AutoSave<WorkspaceStore>>>()
            .single(app.world())
            .unwrap();
        let path = app.world().get::<FilePath>(store).unwrap().0.clone();
        Self {
            app,
            store,
            path,
            _home: home,
        }
    }

    fn load(&mut self, snapshot: DynamicWorld) -> String {
        let body = snapshot
            .serialize(&self.app.world().resource::<AppTypeRegistry>().read())
            .unwrap();
        AtomicPublication::from((self.path.as_ref(), body.as_bytes()))
            .result
            .unwrap();
        <()>::try_from(StoreFiles(&self.path)).unwrap();
        self.app.world_mut().commands().queue(WorkspaceLoad {
            source: None,
            store: self.store,
            path: self.path.clone(),
        });
        self.app.update();
        body
    }

    fn preserved(&self) -> PathBuf {
        self.app
            .world()
            .get::<RestoreFailure>(self.store)
            .unwrap()
            .backup
            .clone()
            .unwrap()
    }
}

#[derive(Reflect)]
struct Unspawnable;

#[derive(Component)]
struct LiveChild;

#[test]
fn duplicate_restored_ids_are_rejected_before_live_state_is_replaced() {
    if HomeEnvGuard::isolated() {
        return;
    }
    for kind in ["space", "pane", "session"] {
        let mut fixture = WorkspaceRestoreFixture::new("duplicate-restored-id");
        let live = fixture.app.world_mut().spawn(SpaceId("shared".into())).id();
        let mut entities = Vec::new();
        for entity in [Entity::from_bits(1), Entity::from_bits(2)] {
            let component: Box<dyn PartialReflect> = match kind {
                "space" => Box::new(SpaceId("shared".into())),
                "pane" => Box::new(PaneId("shared".into())),
                _ => Box::new(SessionId::new("shared")),
            };
            entities.push(DynamicEntity {
                entity,
                components: vec![component],
            });
        }
        let body = fixture.load(DynamicWorld {
            resources: Vec::new(),
            entities,
        });
        assert!(fixture.app.world().get::<SpaceId>(live).is_some());
        assert!(
            fixture
                .app
                .world()
                .resource::<Messages<LayoutRestoreRequest>>()
                .is_empty()
        );
        assert_eq!(fs::read_to_string(&fixture.path).unwrap(), body);
        assert_eq!(fs::read_to_string(fixture.preserved()).unwrap(), body);
        let mut preserved_version = fixture.preserved().into_os_string();
        preserved_version.push(".version");
        assert_eq!(
            fs::read_to_string(PathBuf::from(preserved_version)).unwrap(),
            fs::read_to_string(PathBuf::from(StoreFiles(&fixture.path))).unwrap()
        );
    }
}

#[test]
fn validated_ids_are_scoped_to_the_snapshot_and_then_request_layout_restore() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceRestoreFixture::new("valid-restored-id");
    fixture.app.world_mut().spawn(SpaceId("shared".into()));
    fixture.load(DynamicWorld {
        resources: Vec::new(),
        entities: vec![DynamicEntity {
            entity: Entity::from_bits(1),
            components: vec![Box::new(SpaceId("shared".into()))],
        }],
    });
    assert!(
        fixture
            .app
            .world()
            .get::<RestoreFailure>(fixture.store)
            .is_none()
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&SpaceId>()
            .iter(fixture.app.world())
            .count(),
        1
    );
    assert_eq!(
        fixture
            .app
            .world()
            .resource::<Messages<LayoutRestoreRequest>>()
            .len(),
        1
    );
}

#[test]
fn failed_materialization_removes_partial_entities_and_preserves_the_store() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceRestoreFixture::new("failed-materialization");
    fixture.app.register_type::<Unspawnable>();
    let live = fixture
        .app
        .world_mut()
        .spawn(Name::new("live runtime"))
        .id();
    let baseline = fixture.live_entities();
    let body = fixture.load(DynamicWorld {
        resources: Vec::new(),
        entities: vec![
            DynamicEntity {
                entity: Entity::from_bits(1),
                components: vec![Box::new(Unspawnable)],
            },
            DynamicEntity {
                entity: Entity::from_bits(2),
                components: Vec::new(),
            },
        ],
    });
    assert_eq!(fixture.live_entities(), baseline);
    assert!(fixture.app.world().get::<Name>(live).is_some());
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<LayoutRestoreRequest>>()
            .is_empty()
    );
    assert_eq!(fs::read_to_string(fixture.preserved()).unwrap(), body);
    let restore = fixture
        .app
        .world()
        .get::<WorkspaceRestore>(fixture.store)
        .unwrap();
    assert!(restore.complete);
    assert!(!restore.store_present);
}

#[test]
fn restored_timestamp_only_session_children_are_removed_without_losing_conversation_content() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let mut fixture = WorkspaceSaveFixture::new("empty-session-children");
    fs::write(&fixture.path, "original workspace snapshot").unwrap();
    let session = fixture.app.world_mut().spawn(Session).id();
    let empty = fixture
        .app
        .world_mut()
        .spawn((CreatedAt(1), ChildOf(session)))
        .id();
    let live = fixture
        .app
        .world_mut()
        .spawn((CreatedAt(2), ChildOf(session), LiveChild))
        .id();
    let fresh = fixture
        .app
        .world_mut()
        .spawn((CreatedAt(3), ChildOf(session)))
        .id();
    let message = Message::from("Keep this conversation");
    let content = fixture
        .app
        .world_mut()
        .spawn((
            CreatedAt(4),
            ChildOf(session),
            ConversationEvent,
            MessageContent(message.clone()),
        ))
        .id();
    let other = fixture.app.world_mut().spawn_empty().id();
    let unrelated = fixture
        .app
        .world_mut()
        .spawn((CreatedAt(5), ChildOf(other)))
        .id();
    fixture.app.world_mut().trigger(WorkspaceLoaded {
        entity_map: [empty, live, content, unrelated]
            .into_iter()
            .map(|entity| (entity, entity))
            .collect(),
    });
    fixture.app.world_mut().flush();
    assert!(fixture.app.world().get_entity(empty).is_err());
    for retained in [live, fresh, content, unrelated] {
        assert!(fixture.app.world().get_entity(retained).is_ok());
    }
    assert_eq!(
        fixture
            .app
            .world()
            .get::<MessageContent>(content)
            .unwrap()
            .0,
        message
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Children>(session)
            .unwrap()
            .iter()
            .collect::<HashSet<_>>(),
        [live, fresh, content].into_iter().collect::<HashSet<_>>(),
    );
    let backup = fixture
        .path
        .with_extension("ron.before-empty-session-children");
    assert_eq!(
        fs::read_to_string(backup).unwrap(),
        "original workspace snapshot"
    );
}

#[test]
fn newer_store_schema_is_preserved_and_startup_refused() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let _home = HomeEnvGuard::use_temp_home("newer-store-is-preserved-on-startup");
    let store = PathBuf::from(vmux_profile::StoreDirectory(&vmux_profile::Paths::from(())))
        .join("store.ron");
    let version = PathBuf::from(StoreFiles(&store));
    let newer = (STORE_SCHEMA_VERSION + 1).to_string();
    for body in [b"(resources: {}, entities: {})".as_slice(), &[0xff]] {
        fs::write(&store, body).unwrap();
        fs::write(&version, &newer).unwrap();
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_plugins(WorkspaceStorePlugin);
        app.world_mut().spawn(test_settings());
        app.update();
        assert_eq!(fs::read_to_string(&version).unwrap(), newer);
        assert_eq!(fs::read(&store).unwrap(), body);
        assert!(app.world().contains_resource::<WorkspaceLoadRefused>());
        assert_eq!(app.should_exit(), Some(AppExit::error()));
    }
}

#[test]
fn incompatible_store_is_backed_up_before_starting_a_new_workspace() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let _home = HomeEnvGuard::use_temp_home("incompatible-store-is-backed-up-on-startup");
    let store = PathBuf::from(vmux_profile::StoreDirectory(&vmux_profile::Paths::from(())))
        .join("store.ron");
    let version = PathBuf::from(StoreFiles(&store));
    let original = store_body_with_key("vmux_desktop::ghost::DoesNotExist");
    fs::write(&store, &original).unwrap();
    fs::write(&version, STORE_SCHEMA_VERSION.to_string()).unwrap();

    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PrimitivesPlugin,
        WorkspaceStorePlugin,
        WorkspaceStoredPlugin::<Space>::default(),
    ));
    app.world_mut().spawn(test_settings());
    app.update();

    let backup = store.with_extension(format!("ron.pre-v{STORE_SCHEMA_VERSION}.0"));
    assert_eq!(fs::read_to_string(&backup).unwrap(), original);
    assert!(!store.exists());
    assert!(!app.world().contains_resource::<WorkspaceLoadRefused>());
    assert_eq!(app.should_exit(), None);
    app.world_mut()
        .spawn((Save, Space, Name::new("New workspace")));
    app.world_mut().write_message(AppExit::Success);
    app.update();
    assert!(
        fs::read_to_string(&store)
            .unwrap()
            .contains("New workspace")
    );
    assert_eq!(
        Option::<u32>::from(StoreFiles(&store)),
        Some(STORE_SCHEMA_VERSION)
    );
    assert_eq!(fs::read_to_string(&backup).unwrap(), original);
}

#[test]
fn missing_older_and_invalid_schema_versions_recover_without_overwriting_backups() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let _home = HomeEnvGuard::use_temp_home("older-workspace-schema-backups");
    let store = PathBuf::from(vmux_profile::StoreDirectory(&vmux_profile::Paths::from(())))
        .join("store.ron");
    let store_version = PathBuf::from(StoreFiles(&store));
    for (sequence, version) in [None, Some("3"), Some("invalid")].into_iter().enumerate() {
        if let Some(version) = version {
            fs::write(&store_version, version).unwrap();
        }
        let original = format!("(resources: {{}}, entities: {{}})\n{sequence}");
        fs::write(&store, &original).unwrap();
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_plugins(WorkspaceStorePlugin);
        app.world_mut().spawn(test_settings());
        app.update();
        let backup = store.with_extension(format!("ron.pre-v{STORE_SCHEMA_VERSION}.{sequence}"));
        assert_eq!(fs::read_to_string(&backup).unwrap(), original);
        let mut schema = backup.as_os_str().to_owned();
        schema.push(".version");
        let schema = PathBuf::from(schema);
        if let Some(version) = version {
            assert_eq!(fs::read_to_string(schema).unwrap(), version);
        } else {
            assert!(!schema.exists());
        }
        assert!(!store.exists());
        assert!(!app.world().contains_resource::<WorkspaceLoadRefused>());
        assert_eq!(app.should_exit(), None);
    }
    assert_eq!(
        fs::read_to_string(
            store.with_extension(format!("ron.pre-v{STORE_SCHEMA_VERSION}.1.version"))
        )
        .unwrap(),
        "3"
    );
}

#[test]
fn failed_schema_backup_refuses_startup_without_removing_the_original_store() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let _home = HomeEnvGuard::use_temp_home("failed-workspace-schema-backup");
    let store = PathBuf::from(vmux_profile::StoreDirectory(&vmux_profile::Paths::from(())))
        .join("store.ron");
    let version = PathBuf::from(StoreFiles(&store));
    let original = "(resources: {}, entities: {})";
    fs::write(&store, original).unwrap();
    fs::write(&version, "3").unwrap();
    fs::create_dir(store.with_extension(format!("ron.pre-v{STORE_SCHEMA_VERSION}.0.version")))
        .unwrap();
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins(WorkspaceStorePlugin);
    app.world_mut().spawn(test_settings());
    app.update();
    assert_eq!(fs::read_to_string(&store).unwrap(), original);
    assert_eq!(fs::read_to_string(&version).unwrap(), "3");
    assert!(app.world().contains_resource::<WorkspaceLoadRefused>());
    assert_eq!(app.should_exit(), Some(AppExit::error()));
}

#[test]
fn truncated_and_invalid_registered_components_recover_from_current_schema_stores() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let _home = HomeEnvGuard::use_temp_home("invalid-current-workspace-store");
    let store = PathBuf::from(vmux_profile::StoreDirectory(&vmux_profile::Paths::from(())))
        .join("store.ron");
    let version = PathBuf::from(StoreFiles(&store));
    let invalid_component = store_body_with_key("bevy_ecs::name::Name");
    for body in ["(resources: {}, entities: {", invalid_component.as_str()] {
        fs::write(&store, body).unwrap();
        fs::write(&version, STORE_SCHEMA_VERSION.to_string()).unwrap();
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            AssetPlugin::default(),
        ))
        .register_type::<Name>()
        .add_plugins(WorkspaceStorePlugin);
        app.world_mut().spawn(test_settings());
        app.update();
        let failure = app
            .world_mut()
            .query::<&RestoreFailure>()
            .single(app.world())
            .unwrap();
        let backup = failure.backup.as_ref().unwrap();
        assert_eq!(fs::read_to_string(backup).unwrap(), body);
        assert_eq!(fs::read_to_string(&store).unwrap(), body);
        assert!(!app.world().contains_resource::<WorkspaceLoadRefused>());
        assert_eq!(app.should_exit(), None);
        let restore = app
            .world_mut()
            .query::<&WorkspaceRestore>()
            .single(app.world())
            .unwrap();
        assert!(restore.complete);
        assert!(!restore.store_present);
    }
}

#[test]
fn cold_start_requests_layout_materialization_for_the_bootstrap_space() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let _home = HomeEnvGuard::use_temp_home("bootstrap-layout");
    let mut app = App::new();
    app.add_plugins((
        (
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            time::TimePlugin,
            vmux_ecs::UiIpcPlugin,
            AgentRequestDispatchPlugin,
            vmux_manifest::RegistryPlugin,
        ),
        AssetPlugin::default(),
        PrimitivesPlugin,
        crate::SpacePlugin,
    ));
    app.finish();
    app.cleanup();
    app.world_mut().run_schedule(Startup);

    let mut spaces: Vec<(String, String, bool)> = app
        .world_mut()
        .query_filtered::<(&SpaceId, &Name, Has<vmux_ecs::Active>), With<Space>>()
        .iter(app.world())
        .map(|(id, name, active)| (id.0.clone(), name.as_str().to_owned(), active))
        .collect();
    spaces.sort();
    assert_eq!(
        spaces,
        vec![
            ("space-1".into(), "Personal".into(), true),
            ("work".into(), "Work".into(), false),
        ],
        "cold start creates default Personal and Work spaces"
    );
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<LayoutRestoreRequest>>()
            .drain()
            .count(),
        1,
        "the bootstrap space must enter the layout materialization lifecycle"
    );
}
