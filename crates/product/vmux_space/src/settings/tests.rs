use super::*;
use vmux_manifest::settings::{RawRonFields, SettingsSection};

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
            SpaceProject::from("/repo"),
            SpaceProject {
                parent: Some("/repo".to_string()),
                ..SpaceProject::from("/repo/.worktrees/feat")
            },
        ],
        ..Default::default()
    };
    let () = <()>::from(&mut overrides);
    assert_eq!(overrides.projects.len(), 1);
    assert_eq!(overrides.projects[0].path, "/repo");
    assert_eq!(
        overrides.projects[0].checkout.as_deref(),
        Some("/repo/.worktrees/feat")
    );
}

#[test]
fn startup_dir_resolves_tab_then_space_then_global_with_worktree_fallback() {
    let tmp = vmux_test::TempDir::new("vmux-space-settings").unwrap();
    let tab_dir = tmp.create_dir("tab").unwrap();
    let space_dir = tmp.create_dir("space").unwrap();
    let global_dir = tmp.create_dir("global").unwrap();

    let mut config = SpaceConfig::default();
    let missing_wt = tmp.path().join("missing-worktree");
    let _ = Box::<dyn FnOnce(&mut SpaceConfig) -> bool>::from(SpaceProjectRecord {
        space_id: "my/space".to_string(),
        project: SpaceProject::from((
            space_dir.to_string_lossy().into_owned(),
            missing_wt.to_string_lossy().into_owned(),
        )),
    })(&mut config);

    let from_tab = StartupDir::try_from((
        &config.spaces,
        Some(global_dir.to_str().unwrap()),
        "my-space",
        Some(tab_dir.to_str().unwrap()),
    ))
    .unwrap();
    assert_eq!(from_tab.source, DirSource::Tab);
    assert_eq!(from_tab.path, tab_dir);

    let from_space = StartupDir::try_from((
        &config.spaces,
        Some(global_dir.to_str().unwrap()),
        "my-space",
        None,
    ))
    .unwrap();
    assert_eq!(from_space.source, DirSource::Space);
    assert_eq!(from_space.path, space_dir);

    let from_global = StartupDir::try_from((
        &config.spaces,
        Some(global_dir.to_str().unwrap()),
        "unknown-space",
        None,
    ))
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
        GlobalStartupUrl::from((
            &SpaceKey("team-core".to_string()),
            &spaces,
            "https://global.example",
            "vmux://start/"
        ))
        .0,
        "https://core.example"
    );
    assert_eq!(
        GlobalStartupUrl::from((
            &SpaceKey("other".to_string()),
            &spaces,
            "vmux://sessions/",
            "vmux://start/"
        ))
        .0,
        "vmux://start/"
    );
}
