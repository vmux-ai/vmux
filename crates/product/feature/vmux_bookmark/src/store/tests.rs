use super::*;
use bevy_app::{PostUpdate, Update};
use vmux_api::PageIcon;
use vmux_api::bookmark::BookmarkFolderSettings;
use vmux_test::{TestCorePlugins, TestDriver, TestTempDir};

fn store_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        TestCorePlugins,
    ));
    app
}

#[test]
fn unsupported_icons_do_not_prevent_saved_bookmarks_from_loading() {
    let directory = TestTempDir::new("vmux-bm-icons").unwrap();
    let body = r#"(resources: {}, entities: { 1: (components: {
        "vmux_ecs::Pin": (),
        "vmux_ecs::Uuid": ("retained"),
        "vmux_ecs::BookmarkOrder": (0),
        "vmux_header::system::PageMetadata": (
            title: "Saved bookmark",
            url: "vmux://containers/",
            icon: Builtin(UnsupportedFutureIcon),
            bg_color: None,
        ),
    }) })"#;
    let path = directory.write_file("bookmarks.ron", body).unwrap();
    let mut app = store_app();
    app.add_plugins(SchemaPlugin::<BookmarkStore>::default())
        .add_observer(load_on::<LoadWorld<BookmarkFilter>>);
    app.world_mut().spawn(OfferedBookmarkDefaults::default());
    let load = BookmarkFile(&path).load().unwrap();
    app.world_mut().commands().trigger_load(load);
    TestDriver(&mut app).update_n(2);
    let mut pins = app
        .world_mut()
        .query_filtered::<(&Uuid, &PageMetadata), With<Pin>>();
    let (id, metadata) = pins.single(app.world()).unwrap();
    assert_eq!(id.0, "retained");
    assert_eq!(metadata.url, "vmux://containers/");
    assert!(metadata.icon.is_none());
    assert_eq!(std::fs::read_to_string(path).unwrap(), body);
}

#[test]
fn failed_bookmark_write_retries_after_storage_recovers_without_a_new_edit() {
    let directory = TestTempDir::new("vmux-bm-retry").unwrap();
    let path = directory.create_dir("bookmarks.ron").unwrap();
    let mut app = App::new();
    TestDriver(&mut app).init_harness(1_700_000_000_000);
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        BookmarkStorePlugin,
    ));
    let store = app
        .world_mut()
        .spawn((
            AutoSave::<BookmarkStore>::default(),
            StorePath::new(path.clone()),
            AutoSavePolicy::immediate().with_retry(BackoffPolicy::exponential(
                Duration::from_secs(60),
                Duration::from_secs(60),
            )),
        ))
        .id();
    app.world_mut().spawn((
        Bookmark,
        Uuid("retry".into()),
        PageMetadata {
            url: "https://example.test/".into(),
            ..Default::default()
        },
    ));
    app.world_mut().run_schedule(PostUpdate);
    assert!(path.is_dir());
    assert!(app.world().get::<State>(store).unwrap().dirty.is_some());
    assert!(
        app.world()
            .get::<State>(store)
            .unwrap()
            .error
            .as_deref()
            .is_some()
    );
    std::fs::remove_dir(&path).unwrap();
    TestDriver(&mut app).advance(Duration::from_secs(60));
    assert!(path.is_file());
    let state = app.world().get::<State>(store).unwrap();
    assert!(state.dirty.is_none());
    assert!(state.loaded.is_some());
    assert!(state.error.is_none());
}

#[test]
fn save_then_load_round_trips_bookmarks_and_excludes_save_entities() {
    let dir = TestTempDir::new("vmux-bm-roundtrip").unwrap();
    let path = dir.join("bookmarks.ron");

    let mut save_app = store_app();
    save_app
        .add_plugins(SchemaPlugin::<BookmarkStore>::default())
        .add_observer(save_on::<SaveWorld<BookmarkFilter>>);
    save_app.world_mut().spawn(OfferedBookmarkDefaults {
        urls: vec!["vmux://start/".into()],
        ..Default::default()
    });
    save_app.world_mut().spawn((
        Folder,
        Uuid("f1".into()),
        Name::new("PRs"),
        BookmarkOrder(0),
    ));
    save_app.world_mut().spawn((
        Bookmark,
        Uuid("b1".into()),
        PageMetadata {
            title: "A".into(),
            url: "https://a.test".into(),
            icon: PageIcon::Builtin(vmux_api::BuiltinIcon::Smartphone),
            bg_color: None,
        },
        BookmarkOrder(1),
    ));
    save_app
        .world_mut()
        .spawn((Save, Name::new("excluded-save-entity")));
    let p = path.clone();
    save_app.add_systems(
        Update,
        move |mut c: Commands, types: Query<&Types<BookmarkStore>>| {
            let mut s = SaveWorld::<BookmarkFilter>::into_file(p.clone());
            s.components = types.single().unwrap().filter.clone();
            c.trigger_save(s);
        },
    );
    TestDriver(&mut save_app).update_n(2);

    assert!(path.exists(), "bookmarks.ron written");
    let ron = std::fs::read_to_string(&path).unwrap();
    assert!(ron.contains("b1"), "bookmark uuid persisted");
    assert!(ron.contains("PRs"), "folder name persisted");

    let mut load_app = store_app();
    load_app
        .add_plugins(SchemaPlugin::<BookmarkStore>::default())
        .add_observer(load_on::<LoadWorld<BookmarkFilter>>);
    load_app.world_mut().spawn(BookmarkDefaults::default());
    load_app
        .world_mut()
        .spawn(OfferedBookmarkDefaults::default());
    let p2 = path.clone();
    load_app.add_systems(Update, move |mut c: Commands| {
        c.trigger_load(LoadWorld::<BookmarkFilter>::from_file(p2.clone()));
    });
    TestDriver(&mut load_app).update_n(2);

    let bookmarks = load_app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .iter(load_app.world())
        .cloned()
        .collect::<Vec<_>>();
    let folders = load_app
        .world_mut()
        .query_filtered::<Entity, With<Folder>>()
        .iter(load_app.world())
        .count();
    assert_eq!(bookmarks.len(), 1, "bookmark rebuilt");
    assert_eq!(
        bookmarks[0].icon,
        PageIcon::Builtin(vmux_api::BuiltinIcon::Smartphone)
    );
    assert_eq!(folders, 1, "folder rebuilt");
    let excluded = load_app
        .world_mut()
        .query::<&Name>()
        .iter(load_app.world())
        .any(|name| name.as_str() == "excluded-save-entity");
    assert!(!excluded, "Save-only entity excluded");
    let offered = load_app
        .world_mut()
        .query::<&OfferedBookmarkDefaults>()
        .single(load_app.world())
        .unwrap();
    assert_eq!(offered.urls, ["vmux://start/"]);
    assert!(offered.folders.is_empty());
}

#[test]
fn an_unavailable_icon_does_not_hide_other_bookmarks_or_rewrite_the_source() {
    let directory = TestTempDir::new("vmux-bm-unavailable-icon").unwrap();
    let body = r#"(
        resources: {},
        entities: {
            1: (components: {
                "vmux_ecs::Bookmark": (),
                "vmux_header::system::PageMetadata": (
                    title: "Legacy",
                    url: "vmux://vm/docker/containers",
                    icon: Builtin(UnavailableIcon),
                    bg_color: None,
                ),
            }),
            2: (components: {
                "vmux_ecs::Bookmark": (),
                "vmux_header::system::PageMetadata": (
                    title: "Terminal",
                    url: "vmux://terminal/",
                    icon: Builtin(Terminal),
                    bg_color: None,
                ),
            }),
        },
    )"#;
    let path = directory.write_file("bookmarks.ron", body).unwrap();
    let mut app = store_app();
    app.add_plugins(SchemaPlugin::<BookmarkStore>::default())
        .add_observer(load_on::<LoadWorld<BookmarkFilter>>);
    app.world_mut().spawn(BookmarkDefaults::default());
    app.world_mut().spawn(OfferedBookmarkDefaults::default());
    let load = BookmarkFile(&path).load().unwrap();
    app.world_mut().commands().trigger_load(load);
    app.update();
    let mut bookmarks = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Bookmark>>()
        .iter(app.world())
        .cloned()
        .collect::<Vec<_>>();
    bookmarks.sort_by(|left, right| left.title.cmp(&right.title));
    assert_eq!(bookmarks.len(), 2);
    assert_eq!(bookmarks[0].title, "Legacy");
    assert_eq!(bookmarks[0].url, "vmux://vm/docker/containers");
    assert_eq!(bookmarks[0].icon, PageIcon::None);
    assert_eq!(bookmarks[1].title, "Terminal");
    assert_eq!(
        bookmarks[1].icon,
        PageIcon::Builtin(vmux_api::BuiltinIcon::Terminal)
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), body);
}

#[test]
fn migration_preserves_distinct_existing_vm_and_containers_pins() {
    let defaults = BookmarkDefaults {
        urls: vec!["vmux://vm/".into(), "vmux://vm/docker/containers".into()],
        folders: Vec::new(),
    };
    let mut app = store_app();
    app.world_mut().spawn(defaults);
    app.world_mut().spawn(OfferedBookmarkDefaults {
        urls: vec!["vmux://vm/".into(), "vmux://vm/docker/containers".into()],
        pin_order_revision: 5,
        ..Default::default()
    });
    app.add_plugins(BookmarkStorePlugin);
    app.world_mut().spawn(AutoSave::<BookmarkStore>::default());
    for (order, url) in ["vmux://vm/", "vmux://vm/docker/containers"]
        .into_iter()
        .enumerate()
    {
        app.world_mut().spawn((
            Pin,
            Uuid(url.into()),
            BookmarkOrder(order as u32),
            PageMetadata {
                url: url.into(),
                ..Default::default()
            },
        ));
    }
    app.world_mut().trigger(SeedBookmarkDefaults);
    app.world_mut().flush();
    assert_eq!(
        app.world_mut()
            .query::<&OfferedBookmarkDefaults>()
            .single(app.world())
            .unwrap()
            .vm_root_revision,
        1
    );
    let mut urls = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Pin>>()
        .iter(app.world())
        .map(|metadata| metadata.url.clone())
        .collect::<Vec<_>>();
    urls.sort();
    assert_eq!(urls, ["vmux://vm/", "vmux://vm/docker/containers"]);
}

#[test]
fn legacy_container_pin_moves_after_simulator_without_reordering_other_pins() {
    let defaults = BookmarkDefaults {
        urls: vec!["vmux://simulator/".into(), "vmux://vm/".into()],
        folders: Vec::new(),
    };
    let mut app = store_app();
    app.world_mut().spawn(defaults);
    app.world_mut().spawn(OfferedBookmarkDefaults {
        urls: vec!["vmux://simulator/".into(), "vmux://containers/".into()],
        pin_order_revision: 4,
        ..Default::default()
    });
    app.add_plugins(BookmarkStorePlugin);
    app.world_mut().spawn(AutoSave::<BookmarkStore>::default());
    let mut container = Entity::PLACEHOLDER;
    for (order, url) in [
        "https://first.example/",
        "vmux://simulator/",
        "https://second.example/",
        "vmux://containers/",
    ]
    .into_iter()
    .enumerate()
    {
        let entity = app
            .world_mut()
            .spawn((
                Pin,
                Uuid(url.into()),
                BookmarkOrder(order as u32),
                PageMetadata {
                    url: url.into(),
                    ..Default::default()
                },
            ))
            .id();
        if url == "vmux://containers/" {
            container = entity;
        }
    }
    app.world_mut().trigger(SeedBookmarkDefaults);
    app.world_mut().flush();
    let mut pins = app
        .world_mut()
        .query_filtered::<(&PageMetadata, &BookmarkOrder), With<Pin>>()
        .iter(app.world())
        .map(|(metadata, order)| (order.0, metadata.url.clone()))
        .collect::<Vec<_>>();
    pins.sort();
    assert_eq!(
        pins.into_iter().map(|(_, url)| url).collect::<Vec<_>>(),
        [
            "https://first.example/",
            "vmux://simulator/",
            "vmux://vm/",
            "https://second.example/",
        ]
    );
    assert_eq!(
        app.world().get::<Uuid>(container).unwrap().0,
        "vmux://containers/"
    );
    app.world_mut()
        .entity_mut(container)
        .insert(BookmarkOrder(10));
    app.world_mut().trigger(SeedBookmarkDefaults);
    app.world_mut().flush();
    assert_eq!(app.world().get::<BookmarkOrder>(container).unwrap().0, 10);
    app.world_mut().despawn(container);
    {
        let mut offered = app
            .world_mut()
            .query::<&mut OfferedBookmarkDefaults>()
            .single_mut(app.world_mut())
            .unwrap();
        offered.pin_order_revision = 4;
        offered.vm_root_revision = 0;
        offered.urls = vec!["vmux://simulator/".into(), "vmux://containers/".into()];
    }
    app.world_mut().trigger(SeedBookmarkDefaults);
    app.world_mut().flush();
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<Pin>>()
            .iter(app.world())
            .count(),
        3
    );
}

#[test]
fn new_folders_follow_root_bookmarks_after_vm_pin_migration() {
    let defaults = BookmarkDefaults {
        urls: vec!["vmux://simulator/".into(), "vmux://vm/".into()],
        folders: vec![BookmarkFolderSettings {
            name: "Notes".into(),
            smart: None,
        }],
    };
    let mut app = store_app();
    app.world_mut().spawn(defaults);
    app.world_mut().spawn(OfferedBookmarkDefaults {
        urls: vec!["vmux://simulator/".into()],
        pin_order_revision: 4,
        ..Default::default()
    });
    app.add_plugins(BookmarkStorePlugin);
    app.world_mut().spawn(AutoSave::<BookmarkStore>::default());
    app.world_mut().spawn((
        Pin,
        Uuid("simulator".into()),
        BookmarkOrder(0),
        PageMetadata {
            url: "vmux://simulator/".into(),
            ..Default::default()
        },
    ));
    let bookmark = app
        .world_mut()
        .spawn((
            Pin,
            Bookmark,
            Uuid("custom".into()),
            BookmarkOrder(1),
            PageMetadata {
                url: "https://example.test/".into(),
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().trigger(SeedBookmarkDefaults);
    app.world_mut().flush();
    let mut folders = app
        .world_mut()
        .query_filtered::<(Entity, &BookmarkOrder), With<Folder>>();
    let (folder, order) = folders.single(app.world()).unwrap();
    let order = order.0;
    assert!(order > app.world().get::<BookmarkOrder>(bookmark).unwrap().0);
    assert_eq!(
        app.world().get::<PageMetadata>(bookmark).unwrap().url,
        "https://example.test/"
    );
    app.world_mut().trigger(SeedBookmarkDefaults);
    app.world_mut().flush();
    assert_eq!(folders.iter(app.world()).count(), 1);
    assert_eq!(app.world().get::<BookmarkOrder>(folder).unwrap().0, order);
}

#[test]
fn existing_bookmark_store_receives_missing_defaults() {
    let dir = TestTempDir::new("vmux-bm-defaults").expect("tempdir");
    let path = dir.join("bookmarks.ron");
    let mut save_app = store_app();
    save_app
        .add_plugins(SchemaPlugin::<BookmarkStore>::default())
        .add_observer(save_on::<SaveWorld<BookmarkFilter>>);
    save_app.world_mut().spawn((
        Pin,
        Uuid("existing".into()),
        PageMetadata {
            title: "Existing".into(),
            url: "https://example.com".into(),
            icon: PageIcon::None,
            bg_color: None,
        },
        BookmarkOrder(4),
    ));
    let save_path = path.clone();
    save_app.add_systems(
        Update,
        move |mut commands: Commands, types: Query<&Types<BookmarkStore>>| {
            let filter = types.single().unwrap().filter.clone();
            let mut save = SaveWorld::<BookmarkFilter>::into_file(save_path.clone());
            save.components = filter.clone();
            save.resources = filter;
            commands.trigger_save(save);
        },
    );
    TestDriver(&mut save_app).update_n(2);

    let defaults = BookmarkDefaults {
        urls: vec!["vmux://start/".into(), "vmux://terminal/".into()],
        folders: vec![
            BookmarkFolderSettings {
                name: "Projects".into(),
                smart: Some(SmartBookmarkFolder::Projects),
            },
            BookmarkFolderSettings {
                name: "Knowledge".into(),
                smart: Some(SmartBookmarkFolder::Knowledge),
            },
        ],
    };
    let mut load_app = store_app();
    let store = load_app
        .world_mut()
        .spawn((AutoSave::<BookmarkStore>::default(), Loading))
        .id();
    load_app
        .add_plugins((
            SchemaPlugin::<BookmarkStore>::default(),
            bootstrap::BookmarkBootstrapPlugin,
        ))
        .add_observer(load_on::<LoadWorld<BookmarkFilter>>)
        .add_observer(seed_defaults);
    load_app.world_mut().spawn(defaults);
    load_app
        .world_mut()
        .spawn(OfferedBookmarkDefaults::default());
    load_app
        .world_mut()
        .commands()
        .trigger_load(LoadWorld::<BookmarkFilter>::from_file(path));
    TestDriver(&mut load_app).update_n(2);

    assert!(load_app.world().get::<Ready>(store).is_some());
    assert!(load_app.world().get::<Loading>(store).is_none());

    let mut pins = load_app
        .world_mut()
        .query_filtered::<(&PageMetadata, &BookmarkOrder), With<Pin>>()
        .iter(load_app.world())
        .map(|(metadata, order)| (metadata.url.clone(), order.0))
        .collect::<Vec<_>>();
    pins.sort();
    assert_eq!(
        pins,
        [
            ("https://example.com".into(), 2),
            ("vmux://start/".into(), 0),
            ("vmux://terminal/".into(), 1),
        ]
    );
    assert_eq!(
        load_app
            .world_mut()
            .query::<&OfferedBookmarkDefaults>()
            .single(load_app.world())
            .unwrap()
            .urls,
        ["vmux://start/", "vmux://terminal/"]
    );
    let mut folders = load_app
        .world_mut()
        .query_filtered::<&Name, With<Folder>>()
        .iter(load_app.world())
        .map(|name| name.as_str().to_string())
        .collect::<Vec<_>>();
    folders.sort();
    assert_eq!(folders, ["Knowledge", "Projects"]);
    assert_eq!(
        load_app
            .world_mut()
            .query::<&OfferedBookmarkDefaults>()
            .single(load_app.world())
            .unwrap()
            .folders,
        ["Projects", "Knowledge"]
    );
    let mut smart_folders = load_app
        .world_mut()
        .query::<(&Name, &SmartBookmarkFolder)>()
        .iter(load_app.world())
        .map(|(name, smart)| (name.as_str().to_string(), *smart))
        .collect::<Vec<_>>();
    smart_folders.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(
        smart_folders,
        [
            ("Knowledge".into(), SmartBookmarkFolder::Knowledge),
            ("Projects".into(), SmartBookmarkFolder::Projects),
        ]
    );

    load_app.world_mut().trigger(SeedBookmarkDefaults);
    load_app.update();
    assert_eq!(
        load_app
            .world_mut()
            .query_filtered::<Entity, With<Pin>>()
            .iter(load_app.world())
            .count(),
        3
    );
    assert_eq!(
        load_app
            .world_mut()
            .query_filtered::<Entity, With<Folder>>()
            .iter(load_app.world())
            .count(),
        2
    );
}

#[test]
fn failed_bookmark_deserialization_recovers_store_to_ready_on_post_startup() {
    let directory = TestTempDir::new("vmux-bm-recover").unwrap();
    let path = directory
        .write_file("bookmarks.ron", "not valid ron {{{")
        .unwrap();

    let mut app = store_app();
    app.add_plugins((
        SchemaPlugin::<BookmarkStore>::default(),
        AutoSavePlugin::<BookmarkStore>::default(),
    ))
    .add_observer(load_on::<LoadWorld<BookmarkFilter>>)
    .add_observer(seed_defaults)
    .add_systems(PostStartup, recover_failed_load);
    app.world_mut().spawn(BookmarkDefaults::default());
    app.world_mut().spawn(OfferedBookmarkDefaults::default());

    let store = app
        .world_mut()
        .spawn((
            AutoSave::<BookmarkStore>::default(),
            StorePath::new(path.clone()),
            AutoSavePolicy::immediate(),
            Loading,
        ))
        .id();
    app.world_mut().get_mut::<State>(store).unwrap().phase = vmux_ecs::store::Phase::Materialize;
    let load = BookmarkFile(&path).load().unwrap();
    app.world_mut().commands().trigger_load(load);
    app.update();

    let state = app.world().get::<State>(store).unwrap();
    assert_eq!(state.phase, vmux_ecs::store::Phase::Ready);
    assert!(app.world().get::<Loading>(store).is_none());
    assert!(app.world().get::<Ready>(store).is_some());
    let backups: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("bookmarks.ron.restore-failed-")
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(
        std::fs::read_to_string(backups[0].path()).unwrap(),
        "not valid ron {{{"
    );
}

#[test]
fn startup_load_seeds_default_bookmarks_in_test_mode_without_writing_to_disk() {
    let directory = TestTempDir::new("vmux-bm-startup").unwrap();
    let path = directory.join("bookmarks.ron");
    let defaults = BookmarkDefaults {
        urls: vec!["vmux://start/".into(), "vmux://knowledge/".into()],
        folders: Vec::new(),
    };

    let mut app = store_app();
    app.add_plugins((
        SchemaPlugin::<BookmarkStore>::default(),
        AutoSavePlugin::<BookmarkStore>::default(),
        bootstrap::BookmarkBootstrapPlugin,
    ))
    .add_systems(Startup, load_bookmarks_on_startup);
    app.world_mut().spawn(defaults);
    app.world_mut().spawn(OfferedBookmarkDefaults::default());

    let store = app
        .world_mut()
        .spawn((
            AutoSave::<BookmarkStore>::default(),
            StorePath::new(path.clone()),
            AutoSavePolicy::immediate(),
            AutoSavePaused,
        ))
        .id();
    app.update();

    assert!(app.world().get::<Ready>(store).is_some());
    let urls: Vec<String> = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Pin>>()
        .iter(app.world())
        .map(|metadata| metadata.url.clone())
        .collect();
    assert_eq!(urls.len(), 2);
    assert!(urls.iter().any(|url| url == "vmux://start/"));
    assert!(urls.iter().any(|url| url == "vmux://knowledge/"));
    assert!(!path.exists());
}

#[test]
fn legacy_resource_offered_defaults_migrates_to_component_entity_on_load() {
    let directory = TestTempDir::new("vmux-bm-legacy-offered").unwrap();
    let body = r#"(
        resources: {
            "vmux_desktop::bookmark_persistence::OfferedBookmarkDefaults": (
                urls: ["vmux://start/", "https://example.test/?q=\"quoted\"}"],
                pin_order_revision: 5,
                vm_root_revision: 1,
                folders: ["Projects"],
                folder_bookmarks: [],
            ),
        },
        entities: {
            1: (components: {
                "vmux_ecs::Pin": (),
                "vmux_ecs::Uuid": ("p1"),
                "vmux_ecs::BookmarkOrder": (0),
                "vmux_header::system::PageMetadata": (
                    title: "Start",
                    url: "vmux://start/",
                    icon: None,
                    bg_color: None,
                ),
            }),
        },
    )"#;
    let path = directory.write_file("bookmarks.ron", body).unwrap();
    let mut app = store_app();
    app.add_plugins(SchemaPlugin::<BookmarkStore>::default())
        .add_observer(load_on::<LoadWorld<BookmarkFilter>>);
    let load = BookmarkFile(&path).load().unwrap();
    app.world_mut().commands().trigger_load(load);
    TestDriver(&mut app).update_n(2);
    let offered = app
        .world_mut()
        .query::<&OfferedBookmarkDefaults>()
        .single(app.world())
        .unwrap();
    assert_eq!(
        offered.urls,
        ["vmux://start/", "https://example.test/?q=\"quoted\"}"]
    );
    assert_eq!(offered.pin_order_revision, 5);
    assert_eq!(offered.vm_root_revision, 1);
    assert_eq!(offered.folders, ["Projects"]);
    assert_eq!(
        app.world_mut()
            .query_filtered::<&Uuid, With<Pin>>()
            .single(app.world())
            .unwrap()
            .0,
        "p1"
    );
}
