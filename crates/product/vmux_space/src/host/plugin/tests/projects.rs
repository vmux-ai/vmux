use crate::settings::{GlobalStartupUrl, SpaceConfig, SpaceKey, SpaceOverrides, SpaceProject};
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::space::CurrentSpace;
use vmux_contract::layout::tab::Tab;
use vmux_manifest::settings::{SettingsDocument, SettingsSection};

use super::super::*;
use super::{IdentityFixture, test_settings};

#[test]
fn effective_startup_url_reflects_active_space_override() {
    let mut settings = test_settings();
    settings.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: Some("https://work.example".into()),
            startup_dir: None,
            ..Default::default()
        },
    );

    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
    ))
    .add_systems(Update, update_effective_startup);
    app.world_mut()
        .spawn((settings, GlobalStartupUrl("https://global.example".into())));
    let space = app
        .world_mut()
        .spawn((
            Space,
            SpaceId("work".into()),
            Name::new("Work"),
            Profile {
                name: "Personal".into(),
            },
            CurrentSpace,
        ))
        .id();

    app.update();

    assert_eq!(
        app.world().get::<EffectiveStartupUrl>(space).unwrap().0,
        "https://work.example"
    );
}

#[test]
fn legacy_tab_without_startup_dir_is_not_migrated() {
    let first = vmux_test::TempDir::new("vmux-space-proj-first").unwrap();
    let second = vmux_test::TempDir::new("vmux-space-proj-second").unwrap();
    let mut settings = test_settings();
    settings.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(first.path().to_string_lossy().into_owned()),
            ..Default::default()
        },
    );
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    app.world_mut().spawn(settings);
    let space = app
        .world_mut()
        .spawn((
            Space,
            SpaceId("work".into()),
            Name::new("Work"),
            Profile {
                name: "Personal".into(),
            },
            CurrentSpace,
        ))
        .id();
    let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();

    app.update();

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        None
    );
    <SpaceConfig as SettingsSection>::get_mut_in(app.world_mut())
        .unwrap()
        .spaces
        .get_mut("work")
        .unwrap()
        .startup_dir = Some(second.path().to_string_lossy().into_owned());

    app.update();

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        None
    );
}

#[test]
fn effective_startup_dir_is_stored_on_each_space() {
    let active_dir = vmux_test::TempDir::new("vmux-space-proj-active").unwrap();
    let inactive_dir = vmux_test::TempDir::new("vmux-space-proj-inactive").unwrap();
    let mut settings = test_settings();
    settings.spaces.insert(
        "active".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(active_dir.path().to_string_lossy().into_owned()),
            ..Default::default()
        },
    );
    settings.spaces.insert(
        "inactive".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(inactive_dir.path().to_string_lossy().into_owned()),
            ..Default::default()
        },
    );
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
    ))
    .add_systems(Update, update_effective_startup);
    app.world_mut().spawn(settings);
    let inactive = app
        .world_mut()
        .spawn((Space, SpaceId("inactive".into())))
        .id();
    let active = app
        .world_mut()
        .spawn((Space, SpaceId("active".into()), Active))
        .id();

    app.update();

    assert_eq!(
        app.world().get::<EffectiveStartupDir>(active).unwrap().0,
        Some(active_dir.path().to_path_buf())
    );
    assert_eq!(
        app.world().get::<EffectiveStartupDir>(inactive).unwrap().0,
        Some(inactive_dir.path().to_path_buf())
    );
}

#[test]
fn activating_a_project_moves_only_the_space_default() {
    let mut fixture = IdentityFixture::with_projects(
        "/repo/alpha",
        vec![
            SpaceProject::from("/repo/alpha"),
            SpaceProject::from("/repo/beta"),
        ],
    );
    let tabs: Vec<Entity> = ["/repo/alpha", "/repo/beta"]
        .iter()
        .map(|dir| {
            fixture
                .app
                .world_mut()
                .spawn(Tab {
                    startup_dir: Some((*dir).to_string()),
                    ..Default::default()
                })
                .id()
        })
        .collect();
    let before: Vec<Option<String>> = tabs
        .iter()
        .map(|tab| {
            fixture
                .app
                .world()
                .get::<Tab>(*tab)
                .and_then(|t| t.startup_dir.clone())
        })
        .collect();

    fixture.request(ProjectActivateRequest {
        path: "/repo/beta".into(),
        branch: String::new(),
        checkout: String::new(),
        pane_id: None,
    });

    assert_eq!(fixture.project_state().1.as_deref(), Some("/repo/beta"));
    let after: Vec<Option<String>> = tabs
        .iter()
        .map(|tab| {
            fixture
                .app
                .world()
                .get::<Tab>(*tab)
                .and_then(|t| t.startup_dir.clone())
        })
        .collect();
    assert_eq!(
        before, after,
        "choosing the space's default must leave every open tab where it was"
    );
}

#[test]
fn project_activation_targets_the_space_that_owns_the_pane() {
    let mut settings = test_settings();
    settings.spaces.insert(
        "work".into(),
        SpaceOverrides {
            projects: vec![SpaceProject::from("/repo/work")],
            active_project: Some("/repo/work".into()),
            ..Default::default()
        },
    );
    settings.spaces.insert(
        "other".into(),
        SpaceOverrides {
            projects: vec![
                SpaceProject::from("/repo/other-a"),
                SpaceProject::from("/repo/other-b"),
            ],
            active_project: Some("/repo/other-a".into()),
            ..Default::default()
        },
    );
    let mut fixture = IdentityFixture::new();
    <SpaceConfig as SettingsSection>::set_in(settings, fixture.app.world_mut());
    fixture
        .app
        .world_mut()
        .spawn((Space, SpaceId("work".into()), CurrentSpace));
    let other = fixture
        .app
        .world_mut()
        .spawn((Space, SpaceId("other".into())))
        .id();
    let tab = fixture
        .app
        .world_mut()
        .spawn((Tab::default(), ChildOf(other)))
        .id();
    let pane = fixture.app.world_mut().spawn((Pane, ChildOf(tab))).id();

    fixture.request(ProjectActivateRequest {
        path: "/repo/other-b".into(),
        branch: String::new(),
        checkout: String::new(),
        pane_id: Some(pane.to_bits()),
    });

    let settings = <SpaceConfig as SettingsSection>::get_in(fixture.app.world_mut()).unwrap();
    assert_eq!(
        SpaceKey::try_from((&SpaceKey("work".to_string()), &settings.spaces))
            .ok()
            .and_then(|key| settings.spaces.get(&key.0))
            .unwrap()
            .active_project
            .as_deref(),
        Some("/repo/work")
    );
    assert_eq!(
        SpaceKey::try_from((&SpaceKey("other".to_string()), &settings.spaces))
            .ok()
            .and_then(|key| settings.spaces.get(&key.0))
            .unwrap()
            .active_project
            .as_deref(),
        Some("/repo/other-b")
    );
}

#[test]
fn forgetting_the_active_project_falls_back_to_one_that_remains() {
    let mut fixture = IdentityFixture::with_projects(
        "/repo/beta",
        vec![
            SpaceProject::from("/repo/alpha"),
            SpaceProject::from("/repo/beta"),
        ],
    );

    fixture.request(ProjectForgetRequest {
        path: "/repo/beta".into(),
    });

    assert_eq!(
        fixture.project_state(),
        (vec!["/repo/alpha".to_string()], Some("/repo/alpha".into()))
    );
}

#[test]
fn activating_a_project_the_space_does_not_hold_is_ignored() {
    let mut fixture =
        IdentityFixture::with_projects("/repo/alpha", vec![SpaceProject::from("/repo/alpha")]);

    fixture.request(ProjectActivateRequest {
        path: "/repo/elsewhere".into(),
        branch: String::new(),
        checkout: String::new(),
        pane_id: None,
    });

    assert_eq!(fixture.project_state().1.as_deref(), Some("/repo/alpha"));
}

#[test]
fn missing_startup_dir_remains_unset() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_systems(Update, update_effective_startup);
    app.world_mut().spawn(test_settings());
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("work".into()), Active))
        .id();

    app.update();

    assert_eq!(
        app.world().get::<EffectiveStartupDir>(space).unwrap().0,
        None
    );
}

#[test]
fn unset_startup_dir_is_unchanged_without_relevant_updates() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_systems(Update, update_effective_startup);
    app.world_mut().spawn(test_settings());
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("work".into()), Active))
        .id();

    app.update();
    let first_changed = app
        .world()
        .entity(space)
        .get_ref::<EffectiveStartupDir>()
        .unwrap()
        .last_changed();
    app.update();

    assert_eq!(
        app.world()
            .entity(space)
            .get_ref::<EffectiveStartupDir>()
            .unwrap()
            .last_changed(),
        first_changed
    );
}

#[test]
fn effective_startup_dir_is_unchanged_without_relevant_updates() {
    let dir = vmux_test::TempDir::new("vmux-space-proj-unchanged").unwrap();
    let mut settings = test_settings();
    settings.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(dir.path().to_string_lossy().into_owned()),
            ..Default::default()
        },
    );
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
    ))
    .add_systems(Update, update_effective_startup);
    app.world_mut().spawn(settings);
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("work".into()), Active))
        .id();

    app.update();
    let first_changed = app
        .world()
        .entity(space)
        .get_ref::<EffectiveStartupDir>()
        .unwrap()
        .last_changed();
    app.update();

    assert_eq!(
        app.world()
            .entity(space)
            .get_ref::<EffectiveStartupDir>()
            .unwrap()
            .last_changed(),
        first_changed
    );
}

#[test]
fn effective_startup_dir_re_resolves_when_current_directory_disappears() {
    let primary = vmux_test::TempDir::new("vmux-space-proj-primary").unwrap();
    let fallback = vmux_test::TempDir::new("vmux-space-proj-fallback").unwrap();
    let primary_path = primary.path().to_path_buf();
    let mut settings = test_settings();
    settings.spaces.insert(
        "work".into(),
        SpaceOverrides {
            startup_url: None,
            startup_dir: Some(primary_path.to_string_lossy().into_owned()),
            ..Default::default()
        },
    );
    let mut document = SettingsDocument::default();
    document.values.insert(
        "terminal".to_string(),
        serde_json::json!({
            "startup_dir": fallback.path().to_string_lossy().into_owned(),
        }),
    );
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        LayoutContractPlugin,
    ))
    .add_systems(Update, update_effective_startup);
    app.world_mut().spawn((settings, document));
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("work".into()), Active))
        .id();

    app.update();
    assert_eq!(
        app.world().get::<EffectiveStartupDir>(space).unwrap().0,
        Some(primary_path)
    );

    drop(primary);
    app.update();

    assert_eq!(
        app.world().get::<EffectiveStartupDir>(space).unwrap().0,
        Some(fallback.path().to_path_buf())
    );
}
