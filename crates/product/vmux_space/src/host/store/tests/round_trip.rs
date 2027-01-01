use bevy_asset::AssetPlugin;
use bevy_math::{IVec2, Vec2};
use bevy_window::Window;
use std::fs;
use std::path::PathBuf;

use bevy_ecs::system::Command;
use bevy_reflect::TypePath;
use bevy_window::PrimaryWindow;
use vmux_api::icon::StoredPageIcons;
use vmux_api::{BuiltinIcon, PageIcon};
use vmux_contract::layout::pane::{Pane, PaneId};
use vmux_contract::layout::space::{SideSheetSectionsExpanded, SpaceId};
use vmux_contract::layout::window::WindowGeometry;
use vmux_contract::layout::window::WindowHost;
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_contract::{ArchivedPage, ArchivedPagePosition, ArchivedTabPage, PaneStep, SplitAxis};
use vmux_contract::{TransitionType, Url, Visit, VisitCount, VisitedUrl};
use vmux_ecs::{CreatedAt, LastVisitedAt};
use vmux_store::{LoadWorldSnapshot, Schema};
use vmux_test::{TempDir, TestCorePlugins};

use super::super::commit::SnapshotCaptured;
use super::super::schema::WorkspaceStoreSource;
use super::super::snapshot::{CaptureSnapshot, WorkspaceSavePlan, save_space_to_path};
use super::super::*;
use super::{HomeEnvGuard, registry_app, store_body_with_key};

fn save_app() -> App {
    registry_app()
}

fn load_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        AssetPlugin::default(),
        TestCorePlugins,
        SchemaPlugin,
    ));
    app
}

#[test]
fn url_and_visit_round_trip() {
    let dir = TempDir::new("vmux-space-rt-visit").expect("tempdir");
    let path = dir.join("test_history.ron");

    let mut app_save = save_app();
    app_save.add_plugins((
        WorkspaceStoredPlugin::<Visit>::default(),
        WorkspaceStoredPlugin::<Url>::default(),
        WorkspaceStoredPlugin::<VisitCount>::default(),
        WorkspaceStoredPlugin::<LastVisitedAt>::default(),
        WorkspaceStoredPlugin::<VisitedUrl>::default(),
        WorkspaceStoredPlugin::<TransitionType>::default(),
    ));

    let url_e = app_save
        .world_mut()
        .spawn((
            Save,
            Url,
            PageMetadata {
                url: "https://example.com".into(),
                title: "Example".into(),
                icon: PageIcon::None,
                bg_color: None,
            },
            VisitCount(3),
            LastVisitedAt(1000),
            CreatedAt(500),
        ))
        .id();

    app_save.world_mut().spawn((
        Save,
        Visit,
        VisitedUrl(url_e),
        CreatedAt(900),
        TransitionType::Typed,
    ));

    save_space_to_path(&mut app_save, path.clone());
    app_save.update();

    assert!(path.exists(), "save file should exist");

    let mut app_load = load_app();
    app_load.add_plugins((
        WorkspaceStoredPlugin::<Visit>::default(),
        WorkspaceStoredPlugin::<Url>::default(),
        WorkspaceStoredPlugin::<VisitCount>::default(),
        WorkspaceStoredPlugin::<LastVisitedAt>::default(),
        WorkspaceStoredPlugin::<VisitedUrl>::default(),
        WorkspaceStoredPlugin::<TransitionType>::default(),
    ));
    app_load.update();

    LoadWorldSnapshot::<With<Save>>::from(path)
        .apply(app_load.world_mut())
        .unwrap();
    app_load.update();

    let url_count = app_load
        .world_mut()
        .query::<&Url>()
        .iter(app_load.world())
        .count();
    let visit_count = app_load
        .world_mut()
        .query::<&Visit>()
        .iter(app_load.world())
        .count();
    assert_eq!(url_count, 1, "Url not round-tripped");
    assert_eq!(visit_count, 1, "Visit not round-tripped");

    let (vc, lva, ca) = app_load
        .world_mut()
        .query::<(&VisitCount, &LastVisitedAt, &CreatedAt)>()
        .iter(app_load.world())
        .find(|(vc, _, _)| vc.0 == 3)
        .expect("Url entity fields not round-tripped");
    assert_eq!(vc.0, 3);
    assert_eq!(lva.0, 1000);
    assert_eq!(ca.0, 500);

    let tt = app_load
        .world_mut()
        .query::<&TransitionType>()
        .iter(app_load.world())
        .next()
        .expect("TransitionType not round-tripped");
    assert_eq!(*tt, TransitionType::Typed);
}

#[test]
fn persisted_git_branch_icon_still_loads() {
    let dir = TempDir::new("vmux-space-rt-icon").expect("tempdir");
    let path = dir.join("legacy-git-icon.ron");

    let mut app_save = save_app();
    app_save.world_mut().spawn((
        Save,
        PageMetadata {
            title: "Git".into(),
            url: "git://".into(),
            icon: PageIcon::Builtin(BuiltinIcon::Project),
            bg_color: None,
        },
    ));
    save_space_to_path(&mut app_save, path.clone());
    app_save.update();

    let current = fs::read_to_string(&path).expect("saved store");
    let legacy = current.replacen("Builtin(Project)", "Builtin(GitBranch)", 1);
    assert_ne!(legacy, current, "project icon serialized differently");
    fs::write(&path, legacy).expect("legacy store");

    let mut app_load = load_app();
    app_load.update();
    LoadWorldSnapshot::<With<Save>>::from(path)
        .apply(app_load.world_mut())
        .unwrap();
    app_load.update();

    let metadata = app_load
        .world_mut()
        .query::<&PageMetadata>()
        .single(app_load.world())
        .expect("legacy page metadata loaded");
    assert_eq!(metadata.icon, PageIcon::Builtin(BuiltinIcon::GitBranch));
}

#[test]
fn bookmark_card_choices_survive_workspace_save_and_load() {
    for expanded in [false, true] {
        let directory = TempDir::new("vmux-space-rt-bm").unwrap();
        let path = directory.join("store.ron");
        let mut saved = App::new();
        saved.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TestCorePlugins,
            SchemaPlugin,
            WorkspaceStoredPlugin::<Space>::default(),
            WorkspaceStoredPlugin::<SideSheetSectionsExpanded>::default(),
        ));
        saved.world_mut().spawn((
            Space,
            SideSheetSectionsExpanded {
                bookmarks: expanded,
                ..Default::default()
            },
        ));
        save_space_to_path(&mut saved, path.clone());
        saved.update();

        let mut restored = App::new();
        restored.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            AssetPlugin::default(),
            TestCorePlugins,
            SchemaPlugin,
            WorkspaceStoredPlugin::<Space>::default(),
            WorkspaceStoredPlugin::<SideSheetSectionsExpanded>::default(),
        ));
        restored.update();
        LoadWorldSnapshot::<With<Save>>::from(path)
            .apply(restored.world_mut())
            .unwrap();
        restored.update();
        let sections = restored
            .world_mut()
            .query_filtered::<&SideSheetSectionsExpanded, With<Space>>()
            .single(restored.world())
            .unwrap();
        assert_eq!(sections.bookmarks, expanded);
    }
}

#[test]
fn legacy_side_sheet_sections_load_through_store() {
    let dir = TempDir::new("vmux-space-rt-sheet").expect("tempdir");
    let path = dir
        .write_file(
            "store.ron",
            r#"(
  resources: {},
  entities: {
    1: (
      components: {
        "vmux_desktop::layout::side_sheet::SideSheetSectionsExpanded": (
          projects: true,
          bookmarks: true,
          knowledge: true,
          tools: true,
        ),
      },
    ),
  },
)
"#,
        )
        .expect("write store");

    let mut app = load_app();
    app.register_type::<SideSheetSectionsExpanded>();
    app.update();
    LoadWorldSnapshot::<With<Save>>::from(path)
        .apply(app.world_mut())
        .unwrap();
    app.update();

    let sections = app
        .world_mut()
        .query::<&SideSheetSectionsExpanded>()
        .single(app.world())
        .expect("legacy side sheet sections loaded");
    assert!(sections.bookmarks);
}

#[test]
fn window_geometry_round_trips_through_store() {
    let dir = TempDir::new("vmux-space-rt-geom").expect("tempdir");
    let path = dir.join("store.ron");

    let mut app_save = save_app();
    app_save
        .add_plugins(WorkspaceStoredPlugin::<WindowGeometry>::default())
        .register_type::<Option<IVec2>>()
        .register_type::<Option<Vec2>>();
    app_save.world_mut().spawn((
        Save,
        WindowGeometry {
            fullscreen: true,
            position: Some(IVec2::new(11, 22)),
            size: Some(Vec2::new(640.0, 480.0)),
        },
    ));

    save_space_to_path(&mut app_save, path.clone());
    app_save.update();
    assert!(path.exists(), "store file should exist");

    let mut app_load = load_app();
    app_load
        .register_type::<WindowGeometry>()
        .register_type::<Option<IVec2>>()
        .register_type::<Option<Vec2>>();
    app_load.update();
    LoadWorldSnapshot::<With<Save>>::from(path)
        .apply(app_load.world_mut())
        .unwrap();
    app_load.update();

    let geom = app_load
        .world_mut()
        .query::<&WindowGeometry>()
        .single(app_load.world())
        .expect("WindowGeometry not round-tripped");
    assert!(geom.fullscreen);
    assert_eq!(geom.position, Some(IVec2::new(11, 22)));
    assert_eq!(geom.size, Some(Vec2::new(640.0, 480.0)));
}

#[test]
fn secondary_window_views_are_excluded_from_store() {
    let mut app = App::new();
    let primary_window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow, Save))
        .id();
    let secondary_window = app.world_mut().spawn((Window::default(), Save)).id();
    let primary_root = app.world_mut().spawn(WindowHost(primary_window)).id();
    let secondary_root = app.world_mut().spawn(WindowHost(secondary_window)).id();
    let primary_space = app
        .world_mut()
        .spawn((Save, Space, ChildOf(primary_root)))
        .id();
    let secondary_space = app
        .world_mut()
        .spawn((Save, Space, ChildOf(secondary_root)))
        .id();
    let global = app.world_mut().spawn(Save).id();

    #[derive(Resource, Default)]
    struct CapturedEntities(Vec<Entity>);

    app.init_resource::<CapturedEntities>().add_observer(
        |captured: On<SnapshotCaptured>, mut out: ResMut<CapturedEntities>| {
            if let Some(writer) = &captured.writer {
                out.0 = writer.world.entities.iter().map(|e| e.entity).collect();
            }
        },
    );
    let components = WorkspaceStored::filter(&app.world().resource::<AppTypeRegistry>().read())
        .allow::<Save>()
        .allow::<ChildOf>()
        .allow::<Children>()
        .allow::<Name>();
    CaptureSnapshot {
        capture: Uuid("test-capture".into()),
        target: EntityTarget::new(Entity::PLACEHOLDER),
        revision: 1,
        path: PathBuf::from("test.ron"),
        save: WorkspaceSavePlan {
            exclude_secondary_windows: true,
            components,
        },
        commit: false,
    }
    .apply(app.world_mut());

    let included = &app.world().resource::<CapturedEntities>().0;
    assert!(!included.contains(&secondary_window));
    assert!(!included.contains(&secondary_space));
    assert!(included.contains(&primary_window));
    assert!(included.contains(&primary_space));
    assert!(included.contains(&global));
}

#[test]
fn custom_save_writes_schema_version_next_to_saved_store() {
    if HomeEnvGuard::isolated() {
        return;
    }
    let _home = HomeEnvGuard::use_temp_home("custom-save-schema-version");
    let dir = TempDir::new("vmux-space-rt-custom").expect("tempdir");
    let path = dir.join("custom-store.ron");

    let mut app_save = save_app();
    app_save.add_plugins((
        WorkspaceStoredPlugin::<Space>::default(),
        WorkspaceStoredPlugin::<SpaceId>::default(),
        WorkspaceStoredPlugin::<WindowGeometry>::default(),
    ));
    app_save.world_mut().spawn((
        Save,
        Space,
        SpaceId("space-1".to_string()),
        WindowGeometry {
            fullscreen: false,
            position: None,
            size: None,
        },
    ));

    save_space_to_path(&mut app_save, path.clone());
    app_save.update();

    assert!(path.exists(), "custom store should be saved");
    assert!(
        dir.path().join("store.version").exists(),
        "schema version should be written next to custom store"
    );
    assert!(
        !PathBuf::from(super::super::hydration::StoreFiles(
            &PathBuf::from(vmux_profile::StoreDirectory(&Paths::from(()))).join("store.ron"),
        ))
        .exists(),
        "custom save must not write default store.version"
    );
}

#[test]
fn pane_id_and_position_round_trip_through_store() {
    let dir = TempDir::new("vmux-space-rt-pane").expect("tempdir");
    let path = dir.join("store.ron");

    let mut app_save = save_app();
    app_save
        .add_plugins((
            WorkspaceStoredPlugin::<PaneId>::default(),
            WorkspaceStoredPlugin::<ArchivedPage>::default(),
            WorkspaceStoredPlugin::<ArchivedPagePosition>::default(),
            WorkspaceStoredPlugin::<ArchivedTabPage>::default(),
        ))
        .register_type::<PaneStep>()
        .register_type::<SplitAxis>()
        .register_type::<Vec<PaneStep>>();
    app_save
        .world_mut()
        .spawn((Save, Pane, PaneId("p-1".to_string())));
    app_save.world_mut().spawn((
        Save,
        ArchivedPage {
            url: "https://x".into(),
            ..Default::default()
        },
        ArchivedPagePosition {
            leaf_pane_id: "p-1".into(),
            stack_index: 1,
            pane_path: vec![PaneStep {
                split_id: "root".into(),
                axis: SplitAxis::Column,
                child_index: 2,
                flex_weights: vec![1.0, 4.0],
            }],
        },
        ArchivedTabPage {
            group_id: "tab-group".into(),
            tab_name: "Recovered".into(),
            tab_startup_dir: Some("/tmp/recovered".into()),
            active: true,
        },
    ));
    save_space_to_path(&mut app_save, path.clone());
    app_save.update();
    assert!(path.exists());

    let mut app_load = load_app();
    app_load
        .register_type::<PaneId>()
        .register_type::<ArchivedPage>()
        .register_type::<ArchivedPagePosition>()
        .register_type::<ArchivedTabPage>()
        .register_type::<PaneStep>()
        .register_type::<SplitAxis>()
        .register_type::<Vec<PaneStep>>();
    app_load.update();
    LoadWorldSnapshot::<With<Save>>::from(path)
        .apply(app_load.world_mut())
        .unwrap();
    app_load.update();

    let pid = app_load
        .world_mut()
        .query::<&PaneId>()
        .single(app_load.world())
        .expect("PaneId round-tripped");
    assert_eq!(pid.0, "p-1");
    let pos = app_load
        .world_mut()
        .query::<&ArchivedPagePosition>()
        .single(app_load.world())
        .expect("position round-tripped");
    assert_eq!(pos.leaf_pane_id, "p-1");
    assert_eq!(pos.pane_path[0].child_index, 2);
    assert!(matches!(pos.pane_path[0].axis, SplitAxis::Column));
    let tab = app_load
        .world_mut()
        .query::<&ArchivedTabPage>()
        .single(app_load.world())
        .expect("tab archive metadata round-tripped");
    assert_eq!(tab.group_id, "tab-group");
    assert_eq!(tab.tab_name, "Recovered");
    assert_eq!(tab.tab_startup_dir.as_deref(), Some("/tmp/recovered"));
    assert!(tab.active);
}

#[test]
fn store_with_unregistered_component_type_is_incompatible() {
    let app = registry_app();
    let registry = app.world().resource::<AppTypeRegistry>().read();
    let body = store_body_with_key("vmux_desktop::ghost::DoesNotExist");
    assert!(bool::from(WorkspaceStoreSource(
        body.as_str(),
        Some(&*registry)
    )));
}

#[test]
fn store_with_registered_component_types_is_compatible() {
    let app = registry_app();
    let registry = app.world().resource::<AppTypeRegistry>().read();
    let key = <PageMetadata as TypePath>::type_path();
    let body = store_body_with_key(key);
    assert!(!bool::from(WorkspaceStoreSource(
        body.as_str(),
        Some(&*registry)
    )));
}

#[test]
fn legacy_workspace_resources_are_removed_without_touching_entities() {
    let body = r#"(
  resources: {
    "vmux_bookmark::OfferedBookmarkDefaults": (
      urls: ["vmux://sessions/{active}"],
    ),
  },
  entities: {
    1: (
      components: {
        "PageMetadata": (),
      },
    ),
  },
)
"#;

    let normalized =
        Option::<String>::from(WorkspaceStoreSource(body, None)).expect("legacy resources");

    assert!(normalized.contains("resources: {}"));
    assert!(normalized.contains("PageMetadata"));
    assert!(!normalized.contains("OfferedBookmarkDefaults"));
}

#[test]
fn empty_workspace_resources_need_no_migration() {
    assert!(
        Option::<String>::from(WorkspaceStoreSource("(resources: {}, entities: {})", None))
            .is_none()
    );
}

#[test]
fn unavailable_persisted_icons_fall_back_without_resetting_the_store() {
    let body = r#"
        icon: Builtin(Files),
        icon: Builtin(LegacyProject),
        icon: Builtin(LegacyKeyboard),
"#;
    let (normalized, unknown) = Option::from(StoredPageIcons(body)).expect("unknown icons");

    assert_eq!(unknown, ["LegacyProject", "LegacyKeyboard"]);
    assert_eq!(
        normalized,
        r#"
        icon: Builtin(Files),
        icon: r#None,
        icon: r#None,
"#
    );
}

#[test]
fn available_persisted_icons_need_no_migration() {
    let body = "        icon: Builtin(GitBranch),\n";
    assert_eq!(
        Option::<(String, Vec<String>)>::from(StoredPageIcons(body)),
        None
    );
}

#[test]
fn unavailable_persisted_icon_store_loads_after_migration() {
    let body = r#"(
  resources: {},
  entities: {
    1: (
      components: {
        "vmux_header::system::PageMetadata": (
          title: "Projects",
          url: "vmux://projects/",
          icon: Builtin(LegacyProject),
          bg_color: None,
        ),
      },
    ),
  },
)
"#;
    let (normalized, _) = Option::from(StoredPageIcons(body)).expect("unknown icon");
    let mut app = load_app();
    app.update();
    LoadWorldSnapshot::<With<Save>>::from((PathBuf::from("in-memory.ron"), normalized))
        .apply(app.world_mut())
        .unwrap();
    app.update();

    let metadata = app
        .world_mut()
        .query::<&PageMetadata>()
        .single(app.world())
        .expect("page metadata loaded");
    assert_eq!(metadata.icon, PageIcon::None);
    assert_eq!(metadata.url, "vmux://projects/");
}
