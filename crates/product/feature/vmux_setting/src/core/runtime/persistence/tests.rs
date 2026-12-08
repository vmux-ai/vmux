use super::super::save::{SettingsSavePlugin, SettingsSaveWake};
use super::super::tests::base_settings;
use super::*;
use bevy_ecs::message::Messages;

fn save_test_app() -> App {
    let mut app = App::new();
    app.insert_resource(base_settings())
        .init_resource::<SettingsDefaults>()
        .add_message::<SettingsSaveRequest>()
        .add_message::<SettingsWriteRequest>()
        .add_plugins(SettingsSavePlugin);
    app
}

#[test]
fn request_settings_save_sets_due() {
    let mut app = save_test_app();
    app.world_mut().spawn((
        SettingsSaveDebounce::default(),
        LastSelfWriteHash::default(),
    ));
    app.world_mut()
        .resource_mut::<Messages<SettingsSaveRequest>>()
        .write(SettingsSaveRequest);
    app.update();
    let due = app
        .world_mut()
        .query::<&SettingsSaveDebounce>()
        .single(app.world())
        .unwrap()
        .due;
    assert!(due.is_some());
}

#[test]
fn flush_writes_after_due_elapses() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("settings.ron");
    let mut app = save_test_app();
    app.world_mut().spawn((
        SettingsSaveDebounce {
            due: Some(Instant::now() - Duration::from_secs(1)),
        },
        SettingsPath(config.clone()),
        LastSelfWriteHash::default(),
    ));
    app.update();
    assert!(config.exists());
    let due = app
        .world_mut()
        .query::<&SettingsSaveDebounce>()
        .single(app.world())
        .unwrap()
        .due;
    assert!(due.is_none());
}

#[test]
fn flush_skips_before_due() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("settings.ron");
    let mut app = save_test_app();
    app.world_mut().spawn((
        SettingsSaveDebounce {
            due: Some(Instant::now() + Duration::from_secs(60)),
        },
        SettingsPath(config.clone()),
        LastSelfWriteHash::default(),
    ));
    app.update();
    assert!(!config.exists());
    let due = app
        .world_mut()
        .query::<&SettingsSaveDebounce>()
        .single(app.world())
        .unwrap()
        .due;
    assert!(due.is_some());
}

#[test]
fn reload_settings_reacts_only_to_matching_watch_events() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("settings.ron");
    std::fs::write(&config, r#"(browser: (search_engine: "duckduckgo"))"#).unwrap();
    let other = tempfile::tempdir().unwrap();

    let mut app = App::new();
    app.add_message::<FileWatchEvent>()
        .insert_resource(SettingsDefaults(AppSettings::test_embedded_defaults()))
        .insert_resource(AppSettings::test_embedded_defaults())
        .insert_resource(LayoutSettings::default())
        .insert_resource(ConfirmCloseSettings { enabled: true })
        .insert_resource(ResolvedLocale(vmux_ui::i18n::Locale::requested(None)))
        .add_systems(Update, reload_settings_on_change);
    let runtime = app
        .world_mut()
        .spawn((SettingsPath(config.clone()), LastSelfWriteHash::default()))
        .id();

    app.world_mut().write_message(FileWatchEvent::changed(
        vec![other.path().join("settings.ron")],
        FileWatchEventKind::Modified,
    ));
    app.update();
    assert_eq!(
        app.world().resource::<AppSettings>().browser.search_engine,
        "google"
    );

    app.world_mut().write_message(FileWatchEvent::changed(
        vec![config.clone()],
        FileWatchEventKind::Renamed,
    ));
    app.update();
    assert_eq!(
        app.world().resource::<AppSettings>().browser.search_engine,
        "duckduckgo"
    );

    let self_written = r#"(browser: (search_engine: "bing"))"#;
    std::fs::write(&config, self_written).unwrap();
    app.world_mut()
        .get_mut::<LastSelfWriteHash>(runtime)
        .unwrap()
        .0 = Some(SelfWriteDigest(self_written.as_bytes()).compute());
    app.world_mut().write_message(FileWatchEvent::changed(
        vec![config],
        FileWatchEventKind::Modified,
    ));
    app.update();
    assert_eq!(
        app.world().resource::<AppSettings>().browser.search_engine,
        "duckduckgo"
    );
}

#[test]
fn reload_settings_loads_locale_overrides_from_config_locales_dir() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("settings.ron");
    let locales_dir = dir.path().join("locales");
    std::fs::create_dir_all(&locales_dir).unwrap();
    std::fs::write(locales_dir.join("en-IE.ftl"), "menu-edit = Reloaded Edit\n").unwrap();
    std::fs::write(&config, r#"(appearance: (locale: "en-IE"))"#).unwrap();

    let mut app = App::new();
    app.add_message::<FileWatchEvent>()
        .insert_resource(SettingsDefaults(AppSettings::test_embedded_defaults()))
        .insert_resource(AppSettings::test_embedded_defaults())
        .insert_resource(LayoutSettings::default())
        .insert_resource(ConfirmCloseSettings { enabled: true })
        .insert_resource(ResolvedLocale(vmux_ui::i18n::Locale::from("en-US")))
        .add_systems(Update, reload_settings_on_change);
    app.world_mut()
        .spawn((SettingsPath(config.clone()), LastSelfWriteHash::default()));

    app.world_mut().write_message(FileWatchEvent::changed(
        vec![config],
        FileWatchEventKind::Modified,
    ));
    app.update();

    let resolved = &app.world().resource::<ResolvedLocale>().0;
    assert_eq!(resolved.as_str(), "en-IE");
    assert_eq!(resolved.translate("menu-edit"), "Reloaded Edit");
}

#[test]
fn request_settings_save_schedules_reactive_deadline_wake() {
    let mut app = save_test_app();
    let runtime = app
        .world_mut()
        .spawn((
            SettingsSaveDebounce::default(),
            LastSelfWriteHash::default(),
        ))
        .id();
    app.world_mut()
        .resource_mut::<Messages<SettingsSaveRequest>>()
        .write(SettingsSaveRequest);
    app.update();

    assert!(
        app.world()
            .get::<vmux_ecs::time::Deadline<SettingsSaveWake>>(runtime)
            .is_some()
    );
    assert_eq!(
        vmux_ecs::time::DeadlineSchedulerOps(
            app.world().resource::<vmux_ecs::time::DeadlineScheduler>(),
        )
        .pending_count(),
        1
    );
}

#[test]
fn flush_settings_save_on_exit_persists_pending_debounce_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("settings.ron");
    let defaults = AppSettings::test_embedded_defaults();
    let mut settings = defaults.clone();
    settings.browser.search_engine = "duckduckgo".into();

    let mut app = App::new();
    app.insert_resource(SettingsDefaults(defaults))
        .insert_resource(settings)
        .add_message::<SettingsSaveRequest>()
        .add_message::<SettingsWriteRequest>()
        .add_plugins(SettingsSavePlugin);
    let runtime = app
        .world_mut()
        .spawn((
            SettingsSaveDebounce {
                due: Some(Instant::now() + Duration::from_secs(60)),
            },
            SettingsPath(config.clone()),
            LastSelfWriteHash::default(),
        ))
        .id();

    app.world_mut().write_message(bevy_app::AppExit::Success);
    app.update();

    assert!(
        app.world()
            .get::<SettingsSaveDebounce>(runtime)
            .unwrap()
            .due
            .is_none()
    );
    let written = std::fs::read_to_string(&config).expect("settings flushed on exit");
    assert!(written.contains("duckduckgo"), "{written}");
}
