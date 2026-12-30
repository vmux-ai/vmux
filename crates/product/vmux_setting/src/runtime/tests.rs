use super::*;
use serde::{Deserialize, Serialize};
use vmux_api::avatar::IdenticonVariant;
use vmux_manifest::settings::SettingsSection;
use vmux_ui::theme::ThemePreset;

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, Component)]
struct TestLayoutSettings {
    radius: f32,
}

impl SettingsSection for TestLayoutSettings {
    const KEY: Option<&'static str> = Some("layout");
}

fn test_registry() -> SettingsRegistry {
    let mut app = App::new();
    app.add_plugins((
        SettingsSectionPlugin::<GeneralSettings>::default(),
        SettingsSectionPlugin::<AppearanceSettings>::default(),
        SettingsSectionPlugin::<TestLayoutSettings>::default(),
    ));
    app.world_mut()
        .query::<&SettingsRegistry>()
        .single(app.world())
        .unwrap()
        .clone()
}

fn defaults_map(registry: &SettingsRegistry) -> Map<String, Value> {
    let mut map = Map::new();
    for entry in &registry.entries {
        (entry.write_default)(&mut map).unwrap();
    }
    map
}

#[test]
fn color_scheme_and_appearance_defaults_and_ron_roundtrip() {
    assert_eq!(ColorScheme::default(), ColorScheme::Device);
    let empty = AppearanceSettings::from_ron("()");
    assert_eq!(empty.mode, ColorScheme::Device);
    assert_eq!(empty.locale, "system");

    let light = AppearanceSettings::from_ron("(appearance: (mode: light))");
    assert_eq!(light.mode, ColorScheme::Light);

    let dark = AppearanceSettings::from_ron("(appearance: (mode: dark, locale: \"ja\"))");
    assert_eq!(dark.mode, ColorScheme::Dark);
    assert_eq!(dark.locale, "ja");
}

#[test]
fn general_settings_update_and_sparse_save_roundtrip() {
    let registry = test_registry();
    let defaults = defaults_map(&registry);
    let mut doc = SettingsDocument {
        values: defaults.clone(),
        extra_ron: BTreeMap::new(),
        pending_push: false,
    };
    SettingsPatch {
        path: "update_channel".to_string(),
        value: serde_json::json!("preview"),
        from_agent: false,
    }
    .apply(&registry, &mut doc)
    .unwrap();
    assert!(doc.pending_push);
    let encoded =
        SettingsWriteRequest::try_from((&registry, &doc.values, &defaults, &BTreeMap::new()))
            .unwrap()
            .ron_bytes;
    assert!(encoded.contains("update_channel: preview"), "{encoded}");
    assert!(!encoded.contains("auto_update"), "{encoded}");
    let reloaded = SettingsLoadOutcome::try_from((&registry, &defaults, encoded.as_str())).unwrap();
    assert_eq!(
        reloaded.values.get("update_channel"),
        Some(&serde_json::json!("preview"))
    );
    assert_eq!(
        reloaded.values.get("auto_update"),
        Some(&serde_json::json!(true))
    );
}

#[test]
fn settings_patch_rejects_unknown_path_type_mismatch_and_agent_restricted_keys() {
    let registry = test_registry();
    let defaults = defaults_map(&registry);
    let mut doc = SettingsDocument {
        values: defaults,
        extra_ron: BTreeMap::new(),
        pending_push: false,
    };
    assert!(
        SettingsPatch {
            path: "layout.nope".to_string(),
            value: serde_json::json!(1),
            from_agent: false,
        }
        .apply(&registry, &mut doc)
        .is_err()
    );
    assert!(
        SettingsPatch {
            path: "auto_update".to_string(),
            value: serde_json::json!("yes"),
            from_agent: false,
        }
        .apply(&registry, &mut doc)
        .is_err()
    );
    assert!(
        SettingsPatch {
            path: "auto_update".to_string(),
            value: serde_json::json!(false),
            from_agent: true,
        }
        .apply(&registry, &mut doc)
        .is_err()
    );
    assert_eq!(
        doc.values.get("auto_update"),
        Some(&serde_json::json!(true))
    );
}

#[test]
fn unregistered_sections_are_preserved_across_load_and_sparse_save() {
    let registry = test_registry();
    let defaults = defaults_map(&registry);
    let source = r#"(
        appearance: (mode: dark),
        browser: (search_engine: "duckduckgo"),
    )"#;
    let outcome = SettingsLoadOutcome::try_from((&registry, &defaults, source)).unwrap();
    assert!(outcome.extra_ron.contains_key("browser"));
    let encoded =
        SettingsWriteRequest::try_from((&registry, &outcome.values, &defaults, &outcome.extra_ron))
            .unwrap()
            .ron_bytes;
    assert!(encoded.contains("appearance"), "{encoded}");
    assert!(
        encoded.contains("browser: (search_engine: \"duckduckgo\")"),
        "{encoded}"
    );
}

#[test]
fn content_hash_is_deterministic() {
    let h1 = LastSelfWriteHash::from(b"hello".as_slice());
    let h2 = LastSelfWriteHash::from(b"hello".as_slice());
    let h3 = LastSelfWriteHash::from(b"world".as_slice());
    assert_eq!(h1, h2);
    assert_ne!(h1, h3);
}

#[test]
fn appearance_settings_sync_into_ecs_appearance_state() {
    let mut app = App::new();
    app.add_plugins(SettingsRuntimePlugin);
    app.update();
    {
        let mut appearance = AppearanceSettings::get_mut_in(app.world_mut()).unwrap();
        appearance.mode = ColorScheme::Light;
        appearance.preset = ThemePreset::Ocean;
        appearance.project_icon = IdenticonVariant::Pixel;
        appearance.locale = "en-US".to_string();
    }
    app.update();
    let state = app
        .world_mut()
        .query::<&vmux_contract::AppearanceState>()
        .single(app.world())
        .unwrap()
        .clone();
    assert_eq!(state.mode, ColorScheme::Light);
    assert_eq!(state.preset, "ocean");
    assert_eq!(state.project_icon, IdenticonVariant::Pixel);
    assert_eq!(state.locale, "en-US");
}
