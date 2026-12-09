use super::super::persistence::PartialAppSettings;
use super::*;

#[test]
fn resolve_startup_dir_for_tab_invalid_tab_cascades_to_space() {
    let per = tempfile::tempdir().unwrap();
    let mut s = base_settings();
    s.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(per.path().to_string_lossy().into()),
            ..Default::default()
        },
    );
    assert_eq!(
        StartupDir::resolve(&s, "work", Some("/no/such/tab/xyz-vmux")).map(|dir| dir.path),
        Some(per.path().to_path_buf())
    );
}

#[test]
fn resolve_tab_workspace_dir_rejects_invalid_stored_path_without_fallback() {
    let per = tempfile::tempdir().unwrap();
    let mut s = base_settings();
    s.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(per.path().to_string_lossy().into()),
            ..Default::default()
        },
    );

    assert!(
        AppSettingsOps(&s)
            .workspace_dir("work", Some("/no/such/tab/xyz-vmux"))
            .is_err()
    );
    assert_eq!(
        AppSettingsOps(&s).workspace_dir("work", None).unwrap(),
        Some(per.path().to_path_buf())
    );
}

#[test]
fn validate_tab_workspace_dir_rejects_relative_path() {
    assert!(StartupDir::from_tab(".").is_err());
}

#[test]
fn resolve_startup_dir_for_tab_with_source_reports_level() {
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
        StartupDir::resolve(&s, "work", Some(&tab_dir))
            .unwrap()
            .source,
        DirSource::Tab
    );
    assert_eq!(
        StartupDir::resolve(&s, "work", None).unwrap().source,
        DirSource::Space
    );
    assert_eq!(
        StartupDir::resolve(&s, "other", None).unwrap().source,
        DirSource::Global
    );
    s.terminal = None;
    assert_eq!(StartupDir::resolve(&s, "nospace", None), None);
}

#[test]
fn a_legacy_startup_dir_becomes_the_first_project() {
    let settings =
        AppSettings::test_parse(r#"(spaces: {"work": (startup_dir: "/tmp/alpha")})"#).unwrap();
    let space = settings.spaces.get("work").expect("space");

    assert_eq!(
        space
            .projects
            .iter()
            .map(SpaceProject::in_use)
            .collect::<Vec<_>>(),
        vec!["/tmp/alpha"],
        "the one directory a space remembered has to survive as its first project"
    );
    assert_eq!(space.active_project.as_deref(), Some("/tmp/alpha"));
    assert_eq!(
        space.startup_dir, None,
        "the legacy field is consumed, not left to disagree with the list"
    );
}

#[test]
fn a_migrated_space_survives_a_write_and_reload() {
    let settings = AppSettings::test_parse(r#"(spaces: {"work": (startup_dir: "/tmp/alpha")})"#)
        .expect("legacy");
    let written = settings.test_sparse_ron().expect("serialize");
    let project_id = settings.spaces["work"].projects[0].id.clone();

    let space = AppSettings::test_parse(&written)
        .expect("reload")
        .spaces
        .remove("work")
        .expect("space");

    assert_eq!(space.projects.len(), 1);
    assert_eq!(space.projects[0].path, "/tmp/alpha");
    assert_eq!(space.projects[0].id, project_id);
    assert_eq!(space.active_project.as_deref(), Some("/tmp/alpha"));
}

#[test]
fn a_legacy_space_still_resolves_through_the_space_rung() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut overrides = SpaceOverrides {
        startup_dir: Some(dir.path().to_string_lossy().to_string()),
        ..Default::default()
    };
    overrides.normalize();
    let mut settings = base_settings();
    settings.spaces.insert("work".to_string(), overrides);

    assert_eq!(
        StartupDir::resolve(&settings, "work", None),
        Some(StartupDir {
            path: dir.path().to_path_buf(),
            source: DirSource::Space,
        })
    );
}

#[test]
fn choosing_a_worktree_moves_the_repository_row_instead_of_adding_one() {
    let mut settings = base_settings();
    settings.spaces.insert(
        "work".to_string(),
        SpaceOverrides {
            projects: vec![SpaceProject::at("/repo/vmux-cloud")],
            active_project: Some("/repo/vmux-cloud".to_string()),
            ..Default::default()
        },
    );

    AppSettingsMut(&mut settings).remember_space_project(
        "work",
        SpaceProject::checked_out("/repo/vmux-cloud", "/repo/vmux-cloud/.worktrees/vmx-198"),
    );

    let space = settings.spaces.get("work").expect("space");
    let rows: Vec<(String, String, bool)> = space
        .project_rows()
        .into_iter()
        .map(|row| (row.label, row.path, row.is_active))
        .collect();
    assert_eq!(
        rows,
        vec![(
            "vmux-cloud".to_string(),
            "/repo/vmux-cloud/.worktrees/vmx-198".to_string(),
            true
        )],
        "the worktree replaces the repository's checkout; it never becomes a second row"
    );
}

#[test]
fn checked_out_project_displays_repository_path() {
    let space = SpaceOverrides {
        projects: vec![SpaceProject::checked_out(
            "/repo/vmux",
            "/repo/vmux/.worktrees/vmx-226",
        )],
        ..Default::default()
    };

    let rows = space.project_rows();

    assert_eq!(rows[0].path, "/repo/vmux/.worktrees/vmx-226");
    assert_eq!(rows[0].display_path, "/repo/vmux");
}

#[test]
fn a_worktree_left_over_as_its_own_project_folds_into_its_repository() {
    let mut space = SpaceOverrides {
        projects: vec![
            SpaceProject::at("/repo/dashboard"),
            SpaceProject::legacy_child("/worktrees/a1b2", "/repo/dashboard"),
        ],
        active_project: Some("/worktrees/a1b2".to_string()),
        ..Default::default()
    };

    space.normalize();

    assert_eq!(space.projects.len(), 1, "{:?}", space.projects);
    assert_eq!(space.projects[0].path, "/repo/dashboard");
    assert_eq!(space.projects[0].in_use(), "/worktrees/a1b2");
    assert_eq!(space.active_dir(), Some("/worktrees/a1b2"));
}

#[test]
fn a_worktree_whose_repository_is_not_listed_still_shows_up() {
    let space = SpaceOverrides {
        projects: vec![SpaceProject::checked_out("/repo/gone", "/worktrees/a1b2")],
        ..Default::default()
    };

    let rows = space.project_rows();

    assert_eq!(
        rows.len(),
        1,
        "an unlisted repository must not swallow the row"
    );
    assert_eq!(rows[0].path, "/worktrees/a1b2");
    assert_eq!(rows[0].label, "gone");
}

#[test]
fn repositories_sharing_one_checkout_render_as_one_project() {
    let space = SpaceOverrides {
        projects: vec![
            SpaceProject::checked_out("/repo/vmux-cloud", "/worktrees/vmx-226"),
            SpaceProject::checked_out("/repo/mold-linker", "/worktrees/vmx-226"),
        ],
        active_project: Some("/worktrees/vmx-226".to_string()),
        ..Default::default()
    };

    let rows = space.project_rows();

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label, "vmux-cloud");
    assert!(rows[0].is_worktree);
    assert!(rows[0].is_active);
}

#[test]
fn a_new_space_offers_known_projects_without_claiming_one() {
    let project = tempfile::tempdir().expect("project");
    let path = project.path().to_string_lossy().into_owned();
    let mut settings = base_settings();
    settings.projects.push(SpaceProject::at(path.clone()));

    let rows = AppSettingsOps(&settings).project_rows("new-space");

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].path, path);
    assert!(!rows[0].is_active);
    assert!(!rows[0].missing);
}

#[test]
fn an_existing_space_offers_known_projects_after_its_own_projects() {
    let active = tempfile::tempdir().expect("active project");
    let known = tempfile::tempdir().expect("known project");
    let active_path = active.path().to_string_lossy().into_owned();
    let known_path = known.path().to_string_lossy().into_owned();
    let mut settings = base_settings();
    settings.spaces.insert(
        "work".to_string(),
        SpaceOverrides {
            projects: vec![SpaceProject::at(active_path.clone())],
            active_project: Some(active_path.clone()),
            ..Default::default()
        },
    );
    settings.projects.push(SpaceProject::at(known_path.clone()));

    let rows = AppSettingsOps(&settings).project_rows("work");

    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].path, active_path);
    assert!(rows[0].is_active);
    assert_eq!(rows[1].path, known_path);
    assert!(!rows[1].is_active);
}

#[test]
fn the_space_rung_follows_the_active_project() {
    let first = tempfile::tempdir().expect("tempdir");
    let second = tempfile::tempdir().expect("tempdir");
    let mut settings = base_settings();
    settings.spaces.insert(
        "work".to_string(),
        SpaceOverrides {
            projects: vec![
                SpaceProject::at(first.path().to_string_lossy().to_string()),
                SpaceProject::at(second.path().to_string_lossy().to_string()),
            ],
            active_project: Some(second.path().to_string_lossy().to_string()),
            ..Default::default()
        },
    );

    assert_eq!(
        StartupDir::resolve(&settings, "work", None).map(|dir| dir.path),
        Some(second.path().to_path_buf()),
        "the space rung follows the active project, not merely the first one"
    );
}

#[test]
fn parse_settings_merges_sparse_over_embedded() {
    let s = AppSettings::test_parse(r#"(browser: (startup_url: "https://x.example"))"#).unwrap();
    assert_eq!(s.browser.startup_url, "https://x.example");
    assert_eq!(s.shortcuts.leader.key, "b");
    assert_eq!(s.layout.radius, 8.0);
}

#[test]
fn parse_settings_empty_uses_embedded_defaults() {
    let s = AppSettings::test_parse("()").unwrap();
    assert_eq!(s.shortcuts.leader.key, "b");
    assert!(s.browser.startup_url.is_empty());
    assert_eq!(s.browser.search_engine, "google");
}

#[test]
fn parse_settings_selects_search_engine() {
    let s = AppSettings::test_parse(r#"(browser: (search_engine: "duckduckgo"))"#).unwrap();
    assert_eq!(s.browser.search_engine, "duckduckgo");
}

#[test]
fn apply_settings_update_writes_only_changed_section() {
    let mut settings = AppSettings::test_parse("()").unwrap();
    AppSettingsMut(&mut settings)
        .apply_update(
            "browser.startup_url",
            serde_json::json!("https://x.example"),
        )
        .unwrap();
    let ron = settings.test_sparse_ron().unwrap();
    let sparse: PartialAppSettings = ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .from_str(&ron)
        .unwrap();
    assert_eq!(
        sparse.browser.unwrap().startup_url.as_deref(),
        Some("https://x.example")
    );
    assert!(sparse.shortcuts.is_none());
    assert!(sparse.terminal.is_none());
    let reloaded = AppSettings::test_parse(&ron).unwrap();
    assert_eq!(reloaded.browser.startup_url, "https://x.example");
    assert_eq!(reloaded.shortcuts.leader.key, "b");
}

#[test]
fn sparse_save_omits_terminal_when_unchanged() {
    let s = AppSettings::test_embedded_defaults();
    let ron = s.test_sparse_ron().unwrap();
    assert!(
        !ron.contains("terminal"),
        "unchanged terminal must be omitted: {ron}"
    );
}

#[test]
fn sparse_save_persists_vim_keymap() {
    let mut settings = AppSettings::test_embedded_defaults();
    settings.editor.keymap = vmux_api::editor::KeymapKind::Vim;

    let ron = settings.test_sparse_ron().unwrap();
    assert!(ron.contains("editor: (keymap: vim)"), "{ron}");
    assert!(!ron.contains("word_wrap"), "{ron}");
    assert_eq!(
        AppSettings::test_parse(&ron).unwrap().editor.keymap,
        vmux_api::editor::KeymapKind::Vim
    );
}

#[test]
fn sparse_save_omits_default_equal_theme_fields() {
    let mut s = AppSettings::test_embedded_defaults();
    s.terminal
        .as_mut()
        .unwrap()
        .themes
        .iter_mut()
        .find(|t| t.name == "default")
        .unwrap()
        .font_size = 12.0;

    let ron = s.test_sparse_ron().unwrap();
    assert!(ron.contains("font_size"), "changed field persisted: {ron}");
    assert!(ron.contains("12"), "changed value persisted: {ron}");
    assert!(
        !ron.contains("font_family"),
        "default-equal font_family must be omitted: {ron}"
    );
    assert!(
        !ron.contains("color_scheme"),
        "default-equal color_scheme must be omitted: {ron}"
    );
    assert!(
        !ron.contains("cursor_style"),
        "default-equal cursor_style must be omitted: {ron}"
    );

    let reloaded = AppSettings::test_parse(&ron).unwrap();
    let theme = reloaded.terminal.unwrap().resolve_theme("default");
    assert_eq!(theme.font_size, 12.0);
    assert_eq!(theme.font_family, TerminalTheme::default_font_family());
}

#[test]
fn sparse_save_keeps_genuinely_overridden_field() {
    let mut s = AppSettings::test_embedded_defaults();
    s.terminal
        .as_mut()
        .unwrap()
        .themes
        .iter_mut()
        .find(|t| t.name == "default")
        .unwrap()
        .font_family = "Menlo".to_string();

    let ron = s.test_sparse_ron().unwrap();
    assert!(
        ron.contains("Menlo"),
        "explicit override must be persisted: {ron}"
    );
    let reloaded = AppSettings::test_parse(&ron).unwrap();
    assert_eq!(
        reloaded
            .terminal
            .unwrap()
            .resolve_theme("default")
            .font_family,
        "Menlo"
    );
}

#[test]
fn color_scheme_defaults_to_device() {
    assert_eq!(ColorScheme::default(), ColorScheme::Device);
}

#[test]
fn appearance_absent_falls_back_to_device() {
    let s = AppSettings::test_parse("()").expect("parse empty");
    assert_eq!(s.appearance.mode, ColorScheme::Device);
    assert_eq!(s.appearance.locale, "system");
}

#[test]
fn appearance_round_trips_through_ron() {
    let s = AppSettings::test_parse("(appearance: (mode: light))").expect("parse light");
    assert_eq!(s.appearance.mode, ColorScheme::Light);
    let s =
        AppSettings::test_parse("(appearance: (mode: dark, locale: \"ja\"))").expect("parse dark");
    assert_eq!(s.appearance.mode, ColorScheme::Dark);
    assert_eq!(s.appearance.locale, "ja");
}

#[test]
fn sparse_omits_default_appearance_and_emits_changed() {
    let s = AppSettings::test_embedded_defaults();
    assert!(!s.test_sparse_ron().unwrap().contains("appearance"));
    let mut s = s;
    s.appearance.mode = ColorScheme::Dark;
    s.appearance.locale = "ja".to_string();
    let out = s.test_sparse_ron().unwrap();
    assert!(
        out.contains("appearance"),
        "changed appearance persisted: {out}"
    );
    assert!(out.contains("dark"), "mode value persisted: {out}");
    assert!(out.contains("ja"), "locale value persisted: {out}");
    assert_eq!(
        AppSettings::test_parse(&out).unwrap().appearance.mode,
        ColorScheme::Dark
    );
    assert_eq!(
        AppSettings::test_parse(&out).unwrap().appearance.locale,
        "ja"
    );
}

#[test]
fn sparse_save_preserves_editor_leader_and_mappings() {
    let mut settings = AppSettings::test_embedded_defaults();
    let default_ron = settings.test_sparse_ron().unwrap();
    assert!(!default_ron.contains("leader"), "{default_ron}");
    assert!(!default_ron.contains("mappings"), "{default_ron}");

    settings.editor.leader = ",".to_string();
    settings.editor.mappings.push(vmux_api::editor::KeyMapping {
        mode: "n".to_string(),
        lhs: "<leader>w".to_string(),
        rhs: ":w<CR>".to_string(),
    });
    settings.browser.search_engine = "duckduckgo".to_string();

    let ron = settings.test_sparse_ron().unwrap();
    let reloaded = AppSettings::test_parse(&ron).unwrap();
    assert_eq!(reloaded.editor.leader, ",");
    assert_eq!(reloaded.editor.mappings, settings.editor.mappings);
    assert_eq!(reloaded.browser.search_engine, "duckduckgo");
}

#[test]
fn activate_and_forget_space_project_support_worktree_checkouts() {
    let mut settings = base_settings();
    settings.spaces.insert(
        "work".to_string(),
        SpaceOverrides {
            projects: vec![
                SpaceProject::checked_out("/repo/alpha", "/worktrees/alpha-wt"),
                SpaceProject::checked_out("/repo/beta", "/worktrees/beta-wt"),
            ],
            active_project: Some("/worktrees/alpha-wt".to_string()),
            ..Default::default()
        },
    );

    assert!(AppSettingsMut(&mut settings).activate_space_project("work", "/worktrees/beta-wt"));
    assert_eq!(
        settings.spaces["work"].active_project.as_deref(),
        Some("/worktrees/beta-wt")
    );
    assert!(!AppSettingsMut(&mut settings).activate_space_project("work", "/worktrees/beta-wt"));
    assert!(AppSettingsMut(&mut settings).activate_space_project("work", "/repo/alpha"));
    assert_eq!(
        settings.spaces["work"].active_project.as_deref(),
        Some("/worktrees/alpha-wt")
    );

    assert!(AppSettingsMut(&mut settings).forget_space_project("work", "/worktrees/alpha-wt"));
    assert_eq!(settings.spaces["work"].projects.len(), 1);
    assert_eq!(
        settings.spaces["work"].active_project.as_deref(),
        Some("/worktrees/beta-wt")
    );

    assert!(AppSettingsMut(&mut settings).forget_space_project("work", "/repo/beta"));
    assert!(settings.spaces["work"].projects.is_empty());
    assert_eq!(settings.spaces["work"].active_project, None);
}

#[test]
fn sparse_terminal_override_preserves_default_themes_on_reload() {
    let defaults = AppSettings::test_embedded_defaults();
    let default_themes = defaults.terminal.as_ref().unwrap().themes.clone();
    assert!(!default_themes.is_empty());

    let mut settings = defaults.clone();
    settings.terminal.as_mut().unwrap().confirm_close = false;
    let ron = settings.test_sparse_ron().unwrap();
    assert!(ron.contains("confirm_close: false"), "{ron}");
    assert!(!ron.contains("themes"), "{ron}");

    let reloaded = AppSettings::test_parse(&ron).unwrap();
    let terminal = reloaded.terminal.as_ref().expect("terminal present");
    assert!(!terminal.confirm_close);
    assert_eq!(terminal.themes.len(), default_themes.len());
    assert_eq!(terminal.themes[0].name, default_themes[0].name);
}

#[test]
fn sparse_browser_override_preserves_default_bookmarks_on_reload() {
    let defaults = AppSettings::test_embedded_defaults();
    let parsed = AppSettings::test_parse(r#"(browser: (search_engine: "duckduckgo"))"#).unwrap();
    assert_eq!(parsed.browser.search_engine, "duckduckgo");
    assert_eq!(parsed.browser.bookmarks, defaults.browser.bookmarks);
}
