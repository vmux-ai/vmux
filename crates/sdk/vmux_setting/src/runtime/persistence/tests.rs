use std::fs;
use std::time::Duration;

use bevy_ecs::message::Messages;
use vmux_ecs::time::{Clock, ClockAdvanced, DeadlineScheduler, Debounce, TimePlugin};
use vmux_ecs::watch::{
    FileWatchEvent, FileWatchEventKind, FileWatchPlugin, SuppressWatchPath, WatchContentHash,
};
use vmux_i18n::{Locale, LocalizedText};
use vmux_manifest::settings::{SettingsSection, SettingsSectionPlugin};
use vmux_test::TempDir;

use super::super::save::{SAVE_DEBOUNCE_WINDOW, SettingsSaveDebounce, SettingsSavePlugin};
use super::*;

fn save_test_app() -> (App, Clock) {
    let clock = Clock::from(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins((
            TimePlugin,
            SettingsSectionPlugin::<crate::GeneralSettings>::default(),
            SettingsSectionPlugin::<AppearanceSettings>::default(),
            SettingsSavePlugin,
        ))
        .add_message::<SettingsSaveRequest>()
        .add_message::<SettingsWriteRequest>();
    let registry = app
        .world_mut()
        .query::<&SettingsRegistry>()
        .single(app.world())
        .unwrap()
        .clone();
    let mut values = Map::new();
    for entry in &registry.entries {
        (entry.write_default)(&mut values).unwrap();
    }
    app.world_mut().spawn((
        Name::new("Settings defaults"),
        SettingsDefaults {
            values: values.clone(),
        },
    ));
    let store = app
        .world_mut()
        .query_filtered::<Entity, With<SettingsStore>>()
        .single(app.world())
        .unwrap();
    app.world_mut().entity_mut(store).insert(SettingsDocument {
        values,
        extra_ron: BTreeMap::new(),
        pending_push: false,
    });
    (app, clock)
}

#[test]
fn request_settings_save_sets_due() {
    let (mut app, _clock) = save_test_app();
    let runtime = app.world_mut().spawn(LastSelfWriteHash::default()).id();
    app.world_mut()
        .resource_mut::<Messages<SettingsSaveRequest>>()
        .write(SettingsSaveRequest);
    app.update();
    let due = app
        .world()
        .get::<Debounce<SettingsSaveDebounce>>(runtime)
        .and_then(|debounce| debounce.due_at);
    assert!(due.is_some());
}

#[test]
fn flush_writes_after_due_elapses() {
    let dir = TempDir::new("vmux-setting-flush").unwrap();
    let config = dir.join("settings.ron");
    let (mut app, clock) = save_test_app();
    let runtime = app
        .world_mut()
        .spawn((
            Debounce::<SettingsSaveDebounce>::from((&clock, SAVE_DEBOUNCE_WINDOW)),
            SettingsFileLocation(config.clone()),
            LastSelfWriteHash::default(),
        ))
        .id();
    let _ = ClockAdvanced::from((&*clock, SAVE_DEBOUNCE_WINDOW));
    app.update();
    assert!(config.exists());
    assert!(
        app.world()
            .get::<Debounce<SettingsSaveDebounce>>(runtime)
            .is_none()
    );
}

#[test]
fn flush_skips_before_due() {
    let dir = TempDir::new("vmux-setting-skip").unwrap();
    let config = dir.join("settings.ron");
    let (mut app, clock) = save_test_app();
    let runtime = app
        .world_mut()
        .spawn((
            Debounce::<SettingsSaveDebounce>::from((&clock, Duration::from_secs(60))),
            SettingsFileLocation(config.clone()),
            LastSelfWriteHash::default(),
        ))
        .id();
    app.update();
    assert!(!config.exists());
    assert!(
        app.world()
            .get::<Debounce<SettingsSaveDebounce>>(runtime)
            .is_some()
    );
}

#[test]
fn reload_settings_reacts_only_to_matching_watch_events() {
    let dir = TempDir::new("vmux-setting-reload").unwrap();
    let config = dir
        .write_file("settings.ron", r#"(appearance: (mode: dark))"#)
        .unwrap();
    let other = TempDir::new("vmux-setting-other").unwrap();

    let (mut app, _clock) = save_test_app();
    app.add_plugins(FileWatchPlugin).add_systems(
        Update,
        reload_settings_on_change.after(FileWatchSet::Receive),
    );
    app.world_mut().spawn((
        Name::new("Locale"),
        ResolvedLocale(Locale::from(None::<&str>)),
    ));
    let runtime = app
        .world_mut()
        .spawn((
            SettingsFileLocation(config.clone()),
            FileWatch::non_recursive(dir.path()),
            WatchTargetFile::from(&config),
            LastSelfWriteHash::default(),
        ))
        .id();

    app.world_mut().write_message(FileWatchEvent::changed(
        vec![other.path().join("settings.ron")],
        FileWatchEventKind::Modified,
    ));
    app.update();
    assert_eq!(
        AppearanceSettings::get_in(app.world_mut()).unwrap().mode,
        crate::ColorScheme::Device
    );

    app.world_mut().write_message(FileWatchEvent::changed(
        vec![config.clone()],
        FileWatchEventKind::Renamed,
    ));
    app.update();
    assert_eq!(
        AppearanceSettings::get_in(app.world_mut()).unwrap().mode,
        crate::ColorScheme::Dark
    );

    let self_written = r#"(appearance: (mode: light))"#;
    fs::write(&config, self_written).unwrap();
    app.world_mut().write_message(SuppressWatchPath {
        content_hash: Some(WatchContentHash::from(self_written.as_bytes())),
        ..SuppressWatchPath::from(&config)
    });
    app.world_mut().write_message(FileWatchEvent::changed(
        vec![config.clone()],
        FileWatchEventKind::Modified,
    ));
    app.update();
    assert_eq!(
        AppearanceSettings::get_in(app.world_mut()).unwrap().mode,
        crate::ColorScheme::Dark
    );

    *app.world_mut()
        .get_mut::<LastSelfWriteHash>(runtime)
        .unwrap() = LastSelfWriteHash::from(self_written.as_bytes());
    app.world_mut().write_message(FileWatchEvent::changed(
        vec![config],
        FileWatchEventKind::Modified,
    ));
    app.update();
    assert_eq!(
        AppearanceSettings::get_in(app.world_mut()).unwrap().mode,
        crate::ColorScheme::Dark
    );
}

#[test]
fn reload_settings_loads_locale_overrides_from_config_locales_dir() {
    let dir = TempDir::new("vmux-setting-locales").unwrap();
    dir.write_file("locales/en-IE.ftl", "menu-edit = Reloaded Edit\n")
        .unwrap();
    let config = dir
        .write_file("settings.ron", r#"(appearance: (locale: "en-IE"))"#)
        .unwrap();

    let (mut app, _clock) = save_test_app();
    app.add_plugins(FileWatchPlugin).add_systems(
        Update,
        reload_settings_on_change.after(FileWatchSet::Receive),
    );
    app.world_mut()
        .spawn((Name::new("Locale"), ResolvedLocale(Locale::from("en-US"))));
    app.world_mut().spawn((
        SettingsFileLocation(config.clone()),
        FileWatch::non_recursive(dir.path()),
        WatchTargetFile::from(&config),
        LastSelfWriteHash::default(),
    ));

    app.world_mut().write_message(FileWatchEvent::changed(
        vec![config],
        FileWatchEventKind::Modified,
    ));
    app.update();

    let resolved = app
        .world_mut()
        .query::<&ResolvedLocale>()
        .single(app.world())
        .unwrap()
        .0
        .clone();
    assert_eq!(resolved.as_ref(), "en-IE");
    assert_eq!(
        String::from(LocalizedText(&resolved, "menu-edit")),
        "Reloaded Edit"
    );
}

#[test]
fn request_settings_save_schedules_reactive_deadline_wake() {
    let (mut app, _clock) = save_test_app();
    let runtime = app.world_mut().spawn(LastSelfWriteHash::default()).id();
    app.world_mut()
        .resource_mut::<Messages<SettingsSaveRequest>>()
        .write(SettingsSaveRequest);
    app.update();

    assert!(
        app.world()
            .get::<Debounce<SettingsSaveDebounce>>(runtime)
            .is_some()
    );
    assert_eq!(
        usize::from(
            &app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<DeadlineScheduler>())
                .expect("deadline scheduler")
                .0
        ),
        1
    );
}

#[test]
fn flush_settings_save_on_exit_persists_pending_debounce_immediately() {
    let dir = TempDir::new("vmux-setting-exit").unwrap();
    let config = dir.join("settings.ron");
    let (mut app, clock) = save_test_app();
    AppearanceSettings::get_mut_in(app.world_mut())
        .unwrap()
        .locale = "ja".into();
    let runtime = app
        .world_mut()
        .spawn((
            Debounce::<SettingsSaveDebounce>::from((&clock, Duration::from_secs(60))),
            SettingsFileLocation(config.clone()),
            LastSelfWriteHash::default(),
        ))
        .id();

    app.world_mut().write_message(bevy_app::AppExit::Success);
    app.update();

    assert_eq!(app.should_exit(), Some(bevy_app::AppExit::Success));
    assert!(
        app.world()
            .get::<Debounce<SettingsSaveDebounce>>(runtime)
            .is_none()
    );
    let written = fs::read_to_string(&config).expect("settings flushed on exit");
    assert!(written.contains("ja"), "{written}");
}

#[test]
fn exit_flush_preserves_app_exit_for_other_last_systems_and_should_exit() {
    let dir = TempDir::new("vmux-setting-exit-keep").unwrap();
    let config = dir.join("settings.ron");
    let (mut app, _clock) = save_test_app();
    app.world_mut()
        .spawn((SettingsFileLocation(config), LastSelfWriteHash::default()));

    app.world_mut().write_message(bevy_app::AppExit::Success);
    app.update();

    assert_eq!(app.should_exit(), Some(bevy_app::AppExit::Success));
}
