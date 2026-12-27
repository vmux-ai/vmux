use std::time::Duration;
use vmux_ecs::time::TimePlugin;

use super::super::save::{SAVE_DEBOUNCE_WINDOW, SettingsSaveDebounce, SettingsSavePlugin};
use super::*;
use bevy_ecs::message::Messages;
use vmux_ecs::time::{Clock, Debounce};
use vmux_ecs::watch::{FileWatchEvent, FileWatchEventKind, FileWatchPlugin, SuppressWatchPath};
use vmux_feature::settings::{SettingsSection, SettingsSectionPlugin};
use vmux_test::TestTempDir;

fn save_test_app() -> (App, Clock) {
    let clock = Clock::fake(1_000);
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
    let dir = TestTempDir::new("vmux-setting-flush").unwrap();
    let config = dir.join("settings.ron");
    let (mut app, clock) = save_test_app();
    let runtime = app
        .world_mut()
        .spawn((
            Debounce::<SettingsSaveDebounce>::after(&clock, SAVE_DEBOUNCE_WINDOW),
            SettingsFileLocation(config.clone()),
            LastSelfWriteHash::default(),
        ))
        .id();
    clock.advance(SAVE_DEBOUNCE_WINDOW);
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
    let dir = TestTempDir::new("vmux-setting-skip").unwrap();
    let config = dir.join("settings.ron");
    let (mut app, clock) = save_test_app();
    let runtime = app
        .world_mut()
        .spawn((
            Debounce::<SettingsSaveDebounce>::after(&clock, Duration::from_secs(60)),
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
    let dir = TestTempDir::new("vmux-setting-reload").unwrap();
    let config = dir
        .write_file("settings.ron", r#"(appearance: (mode: dark))"#)
        .unwrap();
    let other = TestTempDir::new("vmux-setting-other").unwrap();

    let (mut app, _clock) = save_test_app();
    app.add_plugins(FileWatchPlugin).add_systems(
        Update,
        reload_settings_on_change.after(FileWatchSet::Receive),
    );
    app.world_mut().spawn((
        Name::new("Locale"),
        ResolvedLocale(vmux_ui::i18n::Locale::requested(None)),
    ));
    let runtime = app
        .world_mut()
        .spawn((
            SettingsFileLocation(config.clone()),
            FileWatch::non_recursive(dir.path()),
            WatchTargetFile::new(&config),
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
    std::fs::write(&config, self_written).unwrap();
    app.world_mut()
        .write_message(SuppressWatchPath::new(&config).with_content_bytes(self_written.as_bytes()));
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
    let dir = TestTempDir::new("vmux-setting-locales").unwrap();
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
    app.world_mut().spawn((
        Name::new("Locale"),
        ResolvedLocale(vmux_ui::i18n::Locale::from("en-US")),
    ));
    app.world_mut().spawn((
        SettingsFileLocation(config.clone()),
        FileWatch::non_recursive(dir.path()),
        WatchTargetFile::new(&config),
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
    assert_eq!(resolved.as_str(), "en-IE");
    assert_eq!(resolved.translate("menu-edit"), "Reloaded Edit");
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
        vmux_ecs::time::DeadlineSchedulerOps(
            app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<vmux_ecs::time::DeadlineScheduler>())
                .expect("deadline scheduler"),
        )
        .pending_count(),
        1
    );
}

#[test]
fn flush_settings_save_on_exit_persists_pending_debounce_immediately() {
    let dir = TestTempDir::new("vmux-setting-exit").unwrap();
    let config = dir.join("settings.ron");
    let (mut app, clock) = save_test_app();
    AppearanceSettings::get_mut_in(app.world_mut())
        .unwrap()
        .locale = "ja".into();
    let runtime = app
        .world_mut()
        .spawn((
            Debounce::<SettingsSaveDebounce>::after(&clock, Duration::from_secs(60)),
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
    let written = std::fs::read_to_string(&config).expect("settings flushed on exit");
    assert!(written.contains("ja"), "{written}");
}

#[test]
fn exit_flush_preserves_app_exit_for_other_last_systems_and_should_exit() {
    let dir = TestTempDir::new("vmux-setting-exit-keep").unwrap();
    let config = dir.join("settings.ron");
    let (mut app, _clock) = save_test_app();
    app.world_mut()
        .spawn((SettingsFileLocation(config), LastSelfWriteHash::default()));

    app.world_mut().write_message(bevy_app::AppExit::Success);
    app.update();

    assert_eq!(app.should_exit(), Some(bevy_app::AppExit::Success));
}
