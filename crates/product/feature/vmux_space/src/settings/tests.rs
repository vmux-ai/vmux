use super::*;
use vmux_feature::settings::{RawRonFields, SettingsSection};

#[test]
fn legacy_startup_dir_migrates_to_projects_and_flags_migration() {
    let raw = r#"(
        spaces: {
            "work": (
                startup_dir: Some("/tmp/legacy"),
            ),
        },
    )"#;
    let fields = RawRonFields::try_from(raw).unwrap();
    assert!(SpaceConfig::needs_migration(&fields.0));
    let mut config = SpaceConfig::default();
    config.apply_ron(&fields.0).unwrap();
    let space = config.spaces.get("work").unwrap();
    assert!(space.startup_dir.is_none());
    assert_eq!(space.active_project.as_deref(), Some("/tmp/legacy"));
    assert_eq!(space.projects.len(), 1);
    assert_eq!(space.projects[0].path, "/tmp/legacy");
    assert!(!space.projects[0].id.is_empty());
    assert_eq!(config.projects.len(), 1);
    assert_eq!(config.projects[0].id, space.projects[0].id);
}

#[test]
fn legacy_child_project_folds_into_parent_checkout() {
    let mut overrides = SpaceOverrides {
        projects: vec![
            SpaceProject::at("/repo"),
            SpaceProject::legacy_child("/repo/.worktrees/feat", "/repo"),
        ],
        ..Default::default()
    };
    overrides.normalize();
    assert_eq!(overrides.projects.len(), 1);
    assert_eq!(overrides.projects[0].path, "/repo");
    assert_eq!(
        overrides.projects[0].checkout.as_deref(),
        Some("/repo/.worktrees/feat")
    );
}

#[test]
fn startup_dir_resolves_tab_then_space_then_global_with_worktree_fallback() {
    let tmp = tempfile::tempdir().unwrap();
    let tab_dir = tmp.path().join("tab");
    let space_dir = tmp.path().join("space");
    let global_dir = tmp.path().join("global");
    std::fs::create_dir_all(&tab_dir).unwrap();
    std::fs::create_dir_all(&space_dir).unwrap();
    std::fs::create_dir_all(&global_dir).unwrap();

    let mut config = SpaceConfig::default();
    let missing_wt = tmp.path().join("missing-worktree");
    SpaceProjectRecord {
        space_id: "my/space".to_string(),
        project: SpaceProject::checked_out(
            space_dir.to_string_lossy().into_owned(),
            missing_wt.to_string_lossy().into_owned(),
        ),
    }
    .remember_into(&mut config);

    let from_tab = StartupDir::resolve(
        &config.spaces,
        Some(global_dir.to_str().unwrap()),
        "my-space",
        Some(tab_dir.to_str().unwrap()),
    )
    .unwrap();
    assert_eq!(from_tab.source, DirSource::Tab);
    assert_eq!(from_tab.path, tab_dir);

    let from_space = StartupDir::resolve(
        &config.spaces,
        Some(global_dir.to_str().unwrap()),
        "my-space",
        None,
    )
    .unwrap();
    assert_eq!(from_space.source, DirSource::Space);
    assert_eq!(from_space.path, space_dir);

    let from_global = StartupDir::resolve(
        &config.spaces,
        Some(global_dir.to_str().unwrap()),
        "unknown-space",
        None,
    )
    .unwrap();
    assert_eq!(from_global.source, DirSource::Global);
    assert_eq!(from_global.path, global_dir);
}

#[test]
fn space_key_resolves_startup_url_with_slug_normalization() {
    let mut spaces = BTreeMap::new();
    spaces.insert(
        "Team/Core".to_string(),
        SpaceOverrides {
            startup_url: Some("https://core.example".to_string()),
            ..Default::default()
        },
    );
    assert_eq!(
        SpaceKey("team-core".to_string()).resolve_startup_url(
            &spaces,
            "https://global.example",
            "vmux://start/"
        ),
        "https://core.example"
    );
    assert_eq!(
        SpaceKey("other".to_string()).resolve_startup_url(
            &spaces,
            "vmux://sessions/",
            "vmux://start/"
        ),
        "vmux://start/"
    );
}
