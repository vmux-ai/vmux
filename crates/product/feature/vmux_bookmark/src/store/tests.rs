use super::*;
use bevy_app::{PostUpdate, Update};
use vmux_api::PageIcon;
use vmux_ecs::time::Clock;
use vmux_setting::AppSettings;

#[test]
fn unsupported_icons_do_not_prevent_saved_bookmarks_from_loading() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("bookmarks.ron");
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
    std::fs::write(&path, body).unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::PrimitivesPlugin,
    ))
    .add_plugins(SchemaPlugin::<BookmarkStore>::default())
    .insert_resource(OfferedBookmarkDefaults::default())
    .add_observer(load_on::<LoadWorld<BookmarkFilter>>);
    let load = BookmarkFile(&path).load().unwrap();
    app.world_mut().commands().trigger_load(load);
    app.update();
    app.update();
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
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("bookmarks.ron");
    std::fs::create_dir(&path).unwrap();
    let clock = Clock::fake(1_700_000_000_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_asset::AssetPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::PrimitivesPlugin,
        ))
        .add_plugins(BookmarkStorePlugin);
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
    assert!(vmux_ecs::store::StateOps(app.world().get::<State>(store).unwrap()).is_dirty());
    assert!(
        vmux_ecs::store::StateOps(app.world().get::<State>(store).unwrap())
            .error()
            .is_some()
    );
    std::fs::remove_dir(&path).unwrap();
    vmux_ecs::time::ClockOps(&clock).advance(Duration::from_secs(60));
    app.update();
    assert!(path.is_file());
    let state = app.world().get::<State>(store).unwrap();
    assert!(!vmux_ecs::store::StateOps(state).is_dirty());
    assert!(vmux_ecs::store::StateOps(state).loaded().is_some());
    assert!(vmux_ecs::store::StateOps(state).error().is_none());
}

#[test]
fn save_then_load_round_trips_bookmarks_and_excludes_save_entities() {
    let dir = std::env::temp_dir().join(format!("vmux-bm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("bookmarks.ron");

    let mut save_app = App::new();
    save_app
        .add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_asset::AssetPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::PrimitivesPlugin,
        ))
        .add_plugins(SchemaPlugin::<BookmarkStore>::default())
        .insert_resource(OfferedBookmarkDefaults {
            urls: vec!["vmux://start/".into()],
            ..Default::default()
        })
        .add_observer(save_on::<SaveWorld<BookmarkFilter>>);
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
    let types = save_app.world().resource::<BookmarkStoreTypes>().clone();
    save_app.add_systems(Update, move |mut c: Commands| {
        let mut s = SaveWorld::<BookmarkFilter>::into_file(p.clone());
        vmux_ecs::store::SchemaFilter(&types).apply(&mut s);
        c.trigger_save(s);
    });
    save_app.update();
    save_app.update();

    assert!(path.exists(), "bookmarks.ron written");
    let ron = std::fs::read_to_string(&path).unwrap();
    assert!(ron.contains("b1"), "bookmark uuid persisted");
    assert!(ron.contains("PRs"), "folder name persisted");

    let mut load_app = App::new();
    load_app
        .add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_asset::AssetPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::PrimitivesPlugin,
        ))
        .add_plugins(SchemaPlugin::<BookmarkStore>::default())
        .init_resource::<BookmarkDefaults>()
        .init_resource::<OfferedBookmarkDefaults>()
        .add_observer(load_on::<LoadWorld<BookmarkFilter>>);
    let p2 = path.clone();
    load_app.add_systems(Update, move |mut c: Commands| {
        c.trigger_load(LoadWorld::<BookmarkFilter>::from_file(p2.clone()));
    });
    load_app.update();
    load_app.update();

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
    assert_eq!(
        load_app.world().resource::<OfferedBookmarkDefaults>().urls,
        ["vmux://start/"]
    );
    assert!(
        load_app
            .world()
            .resource::<OfferedBookmarkDefaults>()
            .folders
            .is_empty()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unavailable_icon_does_not_hide_other_bookmarks_or_rewrite_the_source() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("bookmarks.ron");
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
    std::fs::write(&path, body).unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::PrimitivesPlugin,
    ))
    .add_plugins(SchemaPlugin::<BookmarkStore>::default())
    .init_resource::<BookmarkDefaults>()
    .init_resource::<OfferedBookmarkDefaults>()
    .add_observer(load_on::<LoadWorld<BookmarkFilter>>);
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
    let mut settings = AppSettings::default();
    settings.browser.bookmarks = vec!["vmux://vm/".into(), "vmux://vm/docker/containers".into()];
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::PrimitivesPlugin,
        BookmarkStorePlugin,
    ))
    .insert_resource(BookmarkDefaults::from(&settings))
    .insert_resource(settings)
    .insert_resource(OfferedBookmarkDefaults {
        urls: vec!["vmux://vm/".into(), "vmux://vm/docker/containers".into()],
        pin_order_revision: 5,
        ..Default::default()
    });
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
        app.world()
            .resource::<OfferedBookmarkDefaults>()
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
    let mut settings = AppSettings::default();
    settings.browser.bookmarks = vec!["vmux://simulator/".into(), "vmux://vm/".into()];
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::PrimitivesPlugin,
    ))
    .add_plugins(BookmarkStorePlugin)
    .insert_resource(BookmarkDefaults::from(&settings))
    .insert_resource(settings)
    .insert_resource(OfferedBookmarkDefaults {
        urls: vec!["vmux://simulator/".into(), "vmux://containers/".into()],
        pin_order_revision: 4,
        ..Default::default()
    });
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
        let mut offered = app.world_mut().resource_mut::<OfferedBookmarkDefaults>();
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
    let mut settings = AppSettings::default();
    settings.browser.bookmarks = vec!["vmux://simulator/".into(), "vmux://vm/".into()];
    settings.browser.bookmark_folders = vec![vmux_setting::BookmarkFolderSettings {
        name: "Notes".into(),
        smart: None,
    }];
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::PrimitivesPlugin,
        BookmarkStorePlugin,
    ))
    .insert_resource(BookmarkDefaults::from(&settings))
    .insert_resource(settings)
    .insert_resource(OfferedBookmarkDefaults {
        urls: vec!["vmux://simulator/".into()],
        pin_order_revision: 4,
        ..Default::default()
    });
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
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("bookmarks.ron");
    let mut save_app = App::new();
    save_app
        .add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_asset::AssetPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::PrimitivesPlugin,
        ))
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
    let types = save_app.world().resource::<BookmarkStoreTypes>().clone();
    save_app.add_systems(Update, move |mut commands: Commands| {
        let mut save = SaveWorld::<BookmarkFilter>::into_file(save_path.clone());
        vmux_ecs::store::SchemaFilter(&types).apply(&mut save);
        commands.trigger_save(save);
    });
    save_app.update();
    save_app.update();

    let mut settings = AppSettings::default();
    settings.browser.bookmarks = vec!["vmux://start/".into(), "vmux://terminal/".into()];
    settings.browser.bookmark_folders = vec![
        vmux_setting::BookmarkFolderSettings {
            name: "Projects".into(),
            smart: Some(SmartBookmarkFolder::Projects),
        },
        vmux_setting::BookmarkFolderSettings {
            name: "Knowledge".into(),
            smart: Some(SmartBookmarkFolder::Knowledge),
        },
    ];
    let mut load_app = App::new();
    let store = load_app
        .world_mut()
        .spawn((AutoSave::<BookmarkStore>::default(), Loading))
        .id();
    load_app
        .add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_asset::AssetPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::PrimitivesPlugin,
            SchemaPlugin::<BookmarkStore>::default(),
            bootstrap::BookmarkBootstrapPlugin,
        ))
        .insert_resource(BookmarkDefaults::from(&settings))
        .insert_resource(settings)
        .init_resource::<BookmarkDefaults>()
        .init_resource::<OfferedBookmarkDefaults>()
        .add_observer(load_on::<LoadWorld<BookmarkFilter>>)
        .add_observer(seed_defaults);
    load_app
        .world_mut()
        .commands()
        .trigger_load(LoadWorld::<BookmarkFilter>::from_file(path));
    load_app.update();
    load_app.update();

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
        load_app.world().resource::<OfferedBookmarkDefaults>().urls,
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
            .world()
            .resource::<OfferedBookmarkDefaults>()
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
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("bookmarks.ron");
    std::fs::write(&path, "not valid ron {{{").unwrap();

    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::PrimitivesPlugin,
    ))
    .add_plugins((
        SchemaPlugin::<BookmarkStore>::default(),
        AutoSavePlugin::<BookmarkStore>::default(),
    ))
    .init_resource::<BookmarkDefaults>()
    .init_resource::<OfferedBookmarkDefaults>()
    .add_observer(load_on::<LoadWorld<BookmarkFilter>>)
    .add_observer(seed_defaults)
    .add_systems(PostStartup, recover_failed_load);

    let store = app
        .world_mut()
        .spawn((
            AutoSave::<BookmarkStore>::default(),
            StorePath::new(path.clone()),
            AutoSavePolicy::immediate(),
            Loading,
        ))
        .id();
    vmux_ecs::store::StateMut(&mut app.world_mut().get_mut::<State>(store).unwrap()).materialize();
    let load = BookmarkFile(&path).load().unwrap();
    app.world_mut().commands().trigger_load(load);
    app.update();

    let state = app.world().get::<State>(store).unwrap();
    assert_eq!(
        vmux_ecs::store::StateOps(state).phase(),
        vmux_ecs::store::Phase::Ready
    );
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
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("bookmarks.ron");
    let mut settings = AppSettings::default();
    settings.browser.bookmarks = vec!["vmux://start/".into(), "vmux://knowledge/".into()];

    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        vmux_ecs::time::TimePlugin,
        vmux_ecs::PrimitivesPlugin,
    ))
    .add_plugins((
        SchemaPlugin::<BookmarkStore>::default(),
        AutoSavePlugin::<BookmarkStore>::default(),
        bootstrap::BookmarkBootstrapPlugin,
    ))
    .insert_resource(BookmarkDefaults::from(&settings))
    .init_resource::<OfferedBookmarkDefaults>()
    .add_systems(Startup, load_bookmarks_on_startup);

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
