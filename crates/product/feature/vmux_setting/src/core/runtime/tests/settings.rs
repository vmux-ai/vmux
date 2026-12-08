use super::*;
use crate::state::{EXPLORER_DEFAULT_WIDTH, EXPLORER_MAX_WIDTH, EXPLORER_MIN_WIDTH};

#[test]
fn project_names_and_identity_survive_checkout_changes_and_settings_roundtrip() {
    let defaults = AppSettings::test_embedded_defaults();
    let mut settings = AppSettings::parse_with_defaults(
        r#"(spaces: {"first": (projects: [(path: "/repo/app")]), "second": (projects: [(path: "/repo/app", checkout: "/worktrees/second")])})"#,
        &defaults,
    )
    .unwrap();
    let id = AppSettingsOps(&settings)
        .project("/repo/app")
        .unwrap()
        .id
        .clone();
    assert!(!id.is_empty());
    assert!(AppSettingsProjectsMut(&mut settings).rename_project(&id, "Product workspace"));
    AppSettingsMut(&mut settings).remember_space_project(
        "first",
        SpaceProject::checked_out("/repo/app", "/worktrees/first"),
    );
    let persisted = AppSettingsSparse(&settings)
        .sparse_with_defaults(&defaults)
        .unwrap();
    let restored = AppSettings::parse_with_defaults(&persisted, &defaults).unwrap();
    for space in ["first", "second"] {
        let rows = AppSettingsOps(&restored).project_rows(space);
        let active = rows.iter().find(|row| row.identity == id).unwrap();
        assert_eq!(active.label, "Product workspace");
    }
    assert_eq!(
        AppSettingsOps(&restored)
            .project("/worktrees/first")
            .unwrap()
            .id,
        id
    );
    assert_eq!(
        AppSettingsOps(&restored)
            .project("/worktrees/second")
            .unwrap()
            .id,
        id
    );
}

#[test]
fn acp_agent_config_parses() {
    let cfg: AcpAgentConfig = ron::from_str(
        r#"(id: "vibe-acp", name: "Vibe", command: "uv", args: ["run", "vibe-acp"])"#,
    )
    .unwrap();
    assert_eq!(cfg.id, "vibe-acp");
    assert_eq!(cfg.command, "uv");
    assert!(cfg.env.is_empty());
    assert_eq!(cfg.cwd, None);
}

#[test]
fn agent_settings_default_seeds_acp_agents() {
    let agent = AgentSettings::default();
    for id in ["claude", "codex", "gemini"] {
        assert!(
            agent.acp.iter().any(|c| c.id == id),
            "missing acp agent {id}"
        );
    }
    let codex = agent
        .acp
        .iter()
        .find(|config| config.id == "codex")
        .unwrap();
    assert!(
        codex
            .args
            .contains(&"@agentclientprotocol/codex-acp@latest".to_string())
    );
}

#[test]
fn deprecated_codex_acp_package_is_migrated() {
    let settings = AppSettings::test_parse(
        r#"(
            agent: (
                acp: [(
                    id: "codex",
                    name: "Codex",
                    command: "npx",
                    args: ["-y", "@zed-industries/codex-acp@latest"],
                )],
            ),
        )"#,
    )
    .unwrap();

    assert_eq!(
        settings.agent.acp[0].args,
        ["-y", "@agentclientprotocol/codex-acp@latest"]
    );
}

#[test]
fn custom_codex_acp_package_is_preserved() {
    let settings = AppSettings::test_parse(
        r#"(
            agent: (
                acp: [(
                    id: "codex",
                    name: "Codex",
                    command: "npx",
                    args: ["-y", "custom-codex-acp"],
                )],
            ),
        )"#,
    )
    .unwrap();

    assert_eq!(settings.agent.acp[0].args, ["-y", "custom-codex-acp"]);
}

#[test]
fn agent_defaults_enable_tidy() {
    let s = AgentSettings::default();
    assert!(s.tidy_files);
    assert_eq!(s.tidy_files_max, 5);
    assert!(!s.tidy_files_auto);
}

#[test]
fn agent_defaults_disable_run_placement_override() {
    assert!(!AgentSettings::default().allow_run_placement_override);
}

#[test]
fn legacy_agent_settings_default_run_placement_override_to_disabled() {
    let settings = AppSettings::test_parse("(agent: (follow_files: true))").unwrap();
    assert!(!settings.agent.allow_run_placement_override);
}

#[test]
fn apply_update_enables_run_placement_override() {
    let mut settings = base_settings();
    AppSettingsMut(&mut settings)
        .apply_update(
            "agent.allow_run_placement_override",
            serde_json::json!(true),
        )
        .expect("update ok");
    assert!(settings.agent.allow_run_placement_override);
    let ron = settings.test_sparse_ron().expect("serialize");
    let reparsed = AppSettings::test_parse(&ron).expect("RON parses");
    assert!(reparsed.agent.allow_run_placement_override);
}

#[test]
fn apply_update_sets_tidy_auto_without_clobbering_siblings() {
    let mut s = base_settings();
    assert!(s.agent.follow_files);
    AppSettingsMut(&mut s)
        .apply_update("agent.tidy_files_auto", serde_json::json!(true))
        .expect("update ok");
    assert!(s.agent.tidy_files_auto);
    assert!(s.agent.follow_files, "sibling preserved");
    let ron = s.test_sparse_ron().expect("serialize");
    assert!(ron.contains("tidy_files_auto"));
}

pub(in crate::core::runtime) fn base_settings() -> AppSettings {
    AppSettings {
        browser: BrowserSettings {
            startup_url: String::new(),
            search_engine: BrowserSettings::default_search_engine(),
            auto_reject_cookies: true,
            bookmarks: Default::default(),
            bookmark_folders: Default::default(),
        },
        layout: LayoutSettings {
            radius: 0.0,
            window: WindowSettings { padding: 0.0 },
            pane: PaneSettings::default(),
            side_sheet: SideSheetSettings::default(),
            focus_ring: FocusRingSettings::default(),
        },
        shortcuts: ShortcutSettings::default(),
        terminal: None,
        auto_update: false,
        update_channel: UpdateChannel::Stable,
        agent: AgentSettings::default(),
        spaces: Default::default(),
        projects: Default::default(),
        recording: Default::default(),
        editor: Default::default(),
        appearance: Default::default(),
    }
}

#[test]
fn explorer_settings_default_when_absent() {
    let s = base_settings();
    assert!(!s.editor.explorer.visible());
    assert_eq!(s.editor.explorer.width(), EXPLORER_DEFAULT_WIDTH);
}

#[test]
fn editor_wrap_defaults_match_enabled_vscode_settings() {
    let settings = EditorSettings::default();

    assert_eq!(settings.word_wrap, vmux_api::editor::WordWrap::On);
    assert_eq!(settings.word_wrap_column, 80);
}

#[test]
fn editor_wrap_uses_vscode_setting_values() {
    let settings =
        AppSettings::test_parse("(editor: (word_wrap: wordWrapColumn, word_wrap_column: 100))")
            .unwrap();

    assert_eq!(
        settings.editor.word_wrap,
        vmux_api::editor::WordWrap::WordWrapColumn
    );
    assert_eq!(settings.editor.word_wrap_column, 100);
}

#[test]
fn explorer_settings_present_overrides() {
    let e = ExplorerSettings {
        visible: Some(false),
        width: Some(320),
    };
    assert!(!e.visible());
    assert_eq!(e.width(), 320);
}

#[test]
fn explorer_width_clamps_out_of_range() {
    let huge = ExplorerSettings {
        visible: None,
        width: Some(9000),
    };
    assert_eq!(huge.width(), EXPLORER_MAX_WIDTH);
    let tiny = ExplorerSettings {
        visible: None,
        width: Some(1),
    };
    assert_eq!(tiny.width(), EXPLORER_MIN_WIDTH);
}

#[test]
fn resolve_startup_url_returns_browser_override() {
    let mut s = base_settings();
    s.browser.startup_url = "vmux://services/".into();
    assert_eq!(
        AppSettingsOps(&s).startup_url("space-1", "vmux://start/"),
        "vmux://services/"
    );
}

#[test]
fn resolve_startup_url_defaults_to_start() {
    let s = base_settings();
    assert_eq!(
        AppSettingsOps(&s).startup_url("space-1", "vmux://start/"),
        "vmux://start/"
    );
}

#[test]
fn resolve_startup_url_uses_start_for_empty_browser_url() {
    let mut s = base_settings();
    s.browser.startup_url.clear();
    assert_eq!(
        AppSettingsOps(&s).startup_url("space-1", "vmux://start/"),
        "vmux://start/"
    );
}

#[test]
fn resolve_startup_url_treats_agent_roots_as_start() {
    for url in ["vmux://sessions/", "vmux://sessions"] {
        let mut s = base_settings();
        s.browser.startup_url = url.into();
        assert_eq!(
            AppSettingsOps(&s).startup_url("space-1", "vmux://start/"),
            "vmux://start/",
            "{url}"
        );
    }
}

#[test]
fn resolve_startup_dir_matches_slug_variant_key() {
    let dir = std::env::temp_dir();
    let mut s = base_settings();
    s.spaces.insert(
        "mistralai-dashboard".to_string(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(dir.to_string_lossy().to_string()),
            ..Default::default()
        },
    );
    assert_eq!(
        AppSettingsOps(&s).startup_dir("mistralai/dashboard"),
        Some(dir)
    );
}

#[test]
fn embedded_settings_default_to_start() {
    let s = AppSettings::test_embedded_defaults();
    assert_eq!(
        AppSettingsOps(&s).startup_url("space-1", "vmux://start/"),
        "vmux://start/"
    );
}

#[test]
fn embedded_settings_use_page_pins_instead_of_starter_folders() {
    let settings = AppSettings::test_embedded_defaults();

    assert!(settings.browser.bookmark_folders.is_empty());
}

#[test]
fn resolve_startup_url_prefers_per_space_override() {
    let mut s = base_settings();
    s.browser.startup_url = "https://global.example".into();
    s.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: Some("https://work.example".into()),
            startup_dir: None,
            ..Default::default()
        },
    );
    assert_eq!(
        AppSettingsOps(&s).startup_url("work", "vmux://start/"),
        "https://work.example"
    );
    assert_eq!(
        AppSettingsOps(&s).startup_url("other", "vmux://start/"),
        "https://global.example"
    );
}

#[test]
fn resolve_startup_url_blank_per_space_falls_to_global() {
    let mut s = base_settings();
    s.browser.startup_url = "https://global.example".into();
    s.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: Some("   ".into()),
            startup_dir: None,
            ..Default::default()
        },
    );
    assert_eq!(
        AppSettingsOps(&s).startup_url("work", "vmux://start/"),
        "https://global.example"
    );
}

#[test]
fn app_settings_roundtrips_through_json() {
    let original = base_settings();
    let value = serde_json::to_value(&original).expect("serialize");
    let recovered: AppSettings = serde_json::from_value(value).expect("deserialize");
    assert_eq!(
        recovered.layout.window.padding,
        original.layout.window.padding
    );
    assert_eq!(recovered.layout.pane.gap, original.layout.pane.gap);
    assert_eq!(
        recovered.shortcuts.chord_timeout_ms,
        original.shortcuts.chord_timeout_ms
    );
    assert_eq!(recovered.auto_update, original.auto_update);
    assert_eq!(recovered.update_channel, original.update_channel);
}

#[test]
fn set_at_path_replaces_nested_object_value() {
    let mut root = serde_json::json!({"layout": {"pane": {"gap": 8.0}}});
    path_update::AppSettingsPath::set_at_path(
        &mut root,
        "layout.pane.gap",
        serde_json::json!(12.0),
    )
    .unwrap();
    assert_eq!(root["layout"]["pane"]["gap"], serde_json::json!(12.0));
}

#[test]
fn set_at_path_replaces_array_element_field() {
    let mut root = serde_json::json!({
        "terminal": {"themes": [{"name": "default", "font_size": 14.0}]}
    });
    path_update::AppSettingsPath::set_at_path(
        &mut root,
        "terminal.themes[0].font_size",
        serde_json::json!(16.0),
    )
    .unwrap();
    assert_eq!(
        root["terminal"]["themes"][0]["font_size"],
        serde_json::json!(16.0)
    );
}

#[test]
fn set_at_path_top_level_leaf() {
    let mut root = serde_json::json!({"auto_update": true});
    path_update::AppSettingsPath::set_at_path(&mut root, "auto_update", serde_json::json!(false))
        .unwrap();
    assert_eq!(root["auto_update"], serde_json::json!(false));
}

#[test]
fn set_at_path_unknown_key_errors() {
    let mut root = serde_json::json!({"layout": {}});
    let err =
        path_update::AppSettingsPath::set_at_path(&mut root, "layout.nope", serde_json::json!(1))
            .unwrap_err();
    assert!(
        err.contains("layout.nope"),
        "error must mention path: {err}"
    );
}

#[test]
fn set_at_path_array_out_of_bounds_errors() {
    let mut root = serde_json::json!({"themes": [{"font_size": 14.0}]});
    let err = path_update::AppSettingsPath::set_at_path(
        &mut root,
        "themes[5].font_size",
        serde_json::json!(16.0),
    )
    .unwrap_err();
    assert!(err.contains("themes[5]"), "error must mention path: {err}");
}

#[test]
fn set_at_path_empty_path_errors() {
    let mut root = serde_json::json!({});
    assert!(
        path_update::AppSettingsPath::set_at_path(&mut root, "", serde_json::json!(1)).is_err()
    );
}

#[test]
fn set_at_path_supports_nested_array_indices_and_rejects_unclosed_bracket() {
    let mut root = serde_json::json!({
        "matrix": [[1, 2], [3, 4]]
    });
    path_update::AppSettingsPath::set_at_path(&mut root, "matrix[0][1]", serde_json::json!(99))
        .unwrap();
    assert_eq!(root["matrix"][0][1], serde_json::json!(99));
    assert_eq!(
        crate::core::runtime::persistence::AppSettingsPathParser::parse_path_steps("a[0][1].b")
            .unwrap(),
        vec![
            (Some("a".to_string()), None),
            (None, Some(0)),
            (None, Some(1)),
            (Some("b".to_string()), None),
        ]
    );
    assert!(
        crate::core::runtime::persistence::AppSettingsPathParser::parse_path_steps("foo[").is_err()
    );
    assert!(
        crate::core::runtime::persistence::AppSettingsPathParser::parse_path_steps("a[0][")
            .is_err()
    );
    assert!(
        crate::core::runtime::persistence::AppSettingsPathParser::parse_path_steps("a[0]extra")
            .is_err()
    );
}

#[test]
fn apply_settings_update_changes_pane_gap() {
    let mut settings = base_settings();
    AppSettingsMut(&mut settings)
        .apply_update("layout.pane.gap", serde_json::json!(16.0))
        .expect("apply ok");
    assert_eq!(settings.layout.pane.gap, 16.0);
    let ron_bytes = settings.test_sparse_ron().expect("serialize");
    assert!(ron_bytes.contains("gap"));
    assert!(ron_bytes.contains("16"));
    let reparsed = AppSettings::test_parse(&ron_bytes).expect("RON parses");
    assert_eq!(reparsed.layout.pane.gap, 16.0);
}

#[test]
fn apply_settings_update_changes_top_level_bool() {
    let mut settings = base_settings();
    AppSettingsMut(&mut settings)
        .apply_update("auto_update", serde_json::json!(true))
        .unwrap();
    assert!(settings.auto_update);
}

#[test]
fn apply_settings_update_changes_release_channel() {
    let mut settings = base_settings();
    AppSettingsMut(&mut settings)
        .apply_update("update_channel", serde_json::json!("preview"))
        .expect("apply ok");

    assert_eq!(settings.update_channel, UpdateChannel::Preview);
    let ron = settings.test_sparse_ron().expect("serialize");
    let reparsed = AppSettings::test_parse(&ron).expect("RON parses");
    assert_eq!(reparsed.update_channel, UpdateChannel::Preview);
}

#[test]
fn settings_without_release_channel_default_to_stable() {
    let settings = AppSettings::test_parse("(auto_update: false)").expect("settings parse");

    assert_eq!(settings.update_channel, UpdateChannel::Stable);
}

#[test]
fn apply_settings_update_unknown_path_errors_without_mutating() {
    let mut settings = base_settings();
    let original_gap = settings.layout.pane.gap;
    let err = AppSettingsMut(&mut settings)
        .apply_update("layout.nope", serde_json::json!(1))
        .unwrap_err();
    assert!(err.contains("layout.nope"));
    assert_eq!(settings.layout.pane.gap, original_gap);
}

#[test]
fn apply_settings_update_type_mismatch_errors_without_mutating() {
    let mut settings = base_settings();
    let original_auto = settings.auto_update;
    let err = AppSettingsMut(&mut settings)
        .apply_update("auto_update", serde_json::json!("yes"))
        .unwrap_err();
    assert!(!err.is_empty());
    assert_eq!(settings.auto_update, original_auto);
}

#[test]
fn acp_agent_config_allows_version_only_entry() {
    let cfg: AcpAgentConfig = serde_json::from_value(serde_json::json!({
        "id": "claude",
        "name": "Claude Code",
        "version": "0.11.0",
    }))
    .expect("a version-only acp entry (no command) must parse");
    assert_eq!(cfg.command, "");
    assert_eq!(cfg.version.as_deref(), Some("0.11.0"));
    assert!(cfg.args.is_empty());
}

#[test]
fn content_hash_is_deterministic() {
    let h1 = super::super::persistence::SelfWriteDigest(b"hello").compute();
    let h2 = super::super::persistence::SelfWriteDigest(b"hello").compute();
    let h3 = super::super::persistence::SelfWriteDigest(b"world").compute();
    assert_eq!(h1, h2);
    assert_ne!(h1, h3);
}

#[test]
fn app_settings_spaces_roundtrip_through_ron() {
    let mut s = base_settings();
    s.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: Some("https://work.example".into()),
            startup_dir: Some("/tmp/work".into()),
            ..Default::default()
        },
    );
    let ron = ron::ser::to_string_pretty(&s, ron::ser::PrettyConfig::default()).unwrap();
    let back: AppSettings = ron::de::from_str(&ron).unwrap();
    assert_eq!(
        back.spaces["work"].startup_url.as_deref(),
        Some("https://work.example")
    );
    assert_eq!(
        back.spaces["work"].startup_dir.as_deref(),
        Some("/tmp/work")
    );
}

#[test]
fn embedded_settings_have_empty_spaces_and_no_global_startup_dir() {
    let s = AppSettings::test_embedded_defaults();
    assert!(s.spaces.is_empty());
    assert!(
        s.terminal
            .as_ref()
            .and_then(|t| t.startup_dir.as_ref())
            .is_none()
    );
}

#[test]
fn embedded_default_theme_shell_is_portable() {
    let s = AppSettings::test_embedded_defaults();
    let terminal = s.terminal.expect("embedded settings define terminal");
    let shell = terminal.resolve_theme(&terminal.default_theme).shell;
    assert_eq!(shell, TerminalTheme::default_shell());
}

#[test]
fn resolve_startup_dir_prefers_per_space_then_global() {
    let per = tempfile::tempdir().unwrap();
    let glob = tempfile::tempdir().unwrap();
    let mut s = base_settings();
    s.terminal = Some(TerminalSettings {
        startup_dir: Some(glob.path().to_string_lossy().into()),
        ..Default::default()
    });
    s.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(per.path().to_string_lossy().into()),
            ..Default::default()
        },
    );
    assert_eq!(
        AppSettingsOps(&s).startup_dir("work").as_deref(),
        Some(per.path())
    );
    assert_eq!(
        AppSettingsOps(&s).startup_dir("other").as_deref(),
        Some(glob.path())
    );
    s.terminal = None;
    assert_eq!(AppSettingsOps(&s).startup_dir("space-1"), None);
}

#[test]
fn resolve_startup_dir_invalid_per_space_cascades_to_valid_global() {
    let glob = tempfile::tempdir().unwrap();
    let mut s = base_settings();
    s.terminal = Some(TerminalSettings {
        startup_dir: Some(glob.path().to_string_lossy().into()),
        ..Default::default()
    });
    s.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some("/no/such/dir/xyz-vmux".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        AppSettingsOps(&s).startup_dir("work").as_deref(),
        Some(glob.path())
    );
}

#[test]
fn resolve_startup_dir_all_invalid_returns_none() {
    let mut s = base_settings();
    s.terminal = Some(TerminalSettings {
        startup_dir: Some("/no/such/global/xyz-vmux".into()),
        ..Default::default()
    });
    s.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some("/no/such/dir/xyz-vmux".into()),
            ..Default::default()
        },
    );
    assert_eq!(AppSettingsOps(&s).startup_dir("work"), None);
}

#[test]
fn resolve_startup_dir_for_tab_prefers_tab_then_space() {
    let tab = tempfile::tempdir().unwrap();
    let per = tempfile::tempdir().unwrap();
    let glob = tempfile::tempdir().unwrap();
    let mut s = base_settings();
    s.terminal = Some(TerminalSettings {
        startup_dir: Some(glob.path().to_string_lossy().into()),
        ..Default::default()
    });
    s.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(per.path().to_string_lossy().into()),
            ..Default::default()
        },
    );
    let tab_dir = tab.path().to_string_lossy().into_owned();
    assert_eq!(
        StartupDir::resolve(&s, "work", Some(&tab_dir)).map(|dir| dir.path),
        Some(tab.path().to_path_buf())
    );
    assert_eq!(
        StartupDir::resolve(&s, "work", None).map(|dir| dir.path),
        Some(per.path().to_path_buf())
    );
}
