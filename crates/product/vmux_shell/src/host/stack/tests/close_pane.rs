use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_window::PrimaryWindow;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::PageReady;
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{Active, PageOpenRequest, PageOpenTarget};
use vmux_manifest::settings::SettingsSection;

use crate::LauncherDismissRequest;
use crate::active_pane::{ActiveStack, LocalActiveStackBundle};
use crate::pane::{Pane, PaneSplit, PaneSplitBundle};
use crate::presentation::Transition;
use crate::tab::{CloseTabRequest, Tab};

use super::super::close::ClosePlugin;
use super::super::{CloseRequest, Stack, StackBundle, StackPlugin};
use super::{focused, test_settings};

#[test]
fn closing_last_stack_keeps_tab_workspace_without_hiding_the_current_page() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        StackPlugin,
        crate::archive::ArchivePlugin,
        crate::presentation::PresentationPlugin,
        crate::window::WindowLayoutPlugin,
    ))
    .add_message::<PageOpenRequest>()
    .add_message::<LauncherDismissRequest>();
    <crate::settings::LayoutSettings as SettingsSection>::set_in(test_settings(), app.world_mut());
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack::default()));

    app.world_mut()
        .spawn((bevy_window::Window::default(), PrimaryWindow));
    let space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::SpaceId("s1".to_string()),
            Active,
        ))
        .id();
    let worktree = vmux_test::TempDir::new("vmux-layout-close-pane").unwrap();
    app.world_mut().entity_mut(space).insert((
        crate::space::EffectiveStartupDir(Some(worktree.path().to_path_buf())),
        vmux_contract::EffectiveStartupUrl("vmux://start/".to_string()),
    ));
    let tab_e = app
        .world_mut()
        .spawn((
            Tab {
                name: "Worktree".to_string(),
                startup_dir: Some(worktree.path().to_string_lossy().into_owned()),
            },
            crate::tab::TabWorktree {
                repo_root: worktree.path().to_string_lossy().into_owned(),
                checkout_dir: worktree.path().to_string_lossy().into_owned(),
                branch: "test".to_string(),
                base_ref: "main".to_string(),
            },
            crate::tab::TabWorkspace {
                project_dir: worktree.path().to_string_lossy().into_owned(),
            },
            crate::tab::TabDirDecided,
            crate::tab::TabWorktreeUnavailable {
                message: "stale".to_string(),
            },
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab_e),
        ))
        .id();
    let original_stack = app
        .world_mut()
        .spawn((
            StackBundle::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(pane),
        ))
        .id();
    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();

    assert!(app.world().get_entity(tab_e).is_ok());
    assert!(app.world().get_entity(original_stack).is_ok());
    let replacement_tab = app
        .world_mut()
        .query_filtered::<Entity, With<Tab>>()
        .single(app.world())
        .unwrap();
    assert_eq!(replacement_tab, tab_e);
    assert_eq!(focused(&mut app).tab, Some(replacement_tab));
    let opened = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    let [request] = opened.as_slice() else {
        panic!("the replacement tab opens exactly one page");
    };
    assert_eq!(request.url, "vmux://start/");
    let PageOpenTarget::Stack(new_stack) = request.target else {
        panic!("the page is opened into a stack");
    };
    assert_eq!(
        app.world().get::<Transition>(new_stack),
        Some(&Transition::from((original_stack, original_stack, None)))
    );
    app.world_mut().spawn((
        crate::cef::Browser,
        PageReady,
        vmux_ecs::PagePresented,
        crate::hosted_page::SurfacePresentationReady,
        ChildOf(new_stack),
    ));
    for _ in 0..3 {
        app.update();
    }

    assert!(app.world().get_entity(original_stack).is_err());
    assert!(
        app.world()
            .get::<crate::tab::TabWorkspace>(replacement_tab)
            .is_some()
    );
    assert!(
        app.world()
            .get::<crate::tab::TabWorktree>(replacement_tab)
            .is_some()
    );
    assert!(
        app.world()
            .get::<crate::tab::TabDirDecided>(replacement_tab)
            .is_some()
    );
    assert!(
        app.world()
            .get::<crate::tab::TabWorktreeUnavailable>(replacement_tab)
            .is_some()
    );
    assert_eq!(
        app.world().get::<Tab>(replacement_tab).unwrap().startup_dir,
        Some(worktree.path().to_string_lossy().into_owned())
    );
    let new_pane = app
        .world()
        .get::<ChildOf>(new_stack)
        .map(Relationship::get)
        .unwrap();
    assert_eq!(
        app.world().get::<ChildOf>(new_pane).map(Relationship::get),
        Some(replacement_tab)
    );
}

#[test]
fn closing_last_stack_in_tab_closes_the_tab_when_another_tab_exists() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        StackPlugin,
        crate::archive::ArchivePlugin,
    ))
    .add_message::<crate::TabLayoutSpawnRequest>()
    .add_message::<PageOpenRequest>()
    .add_message::<LauncherDismissRequest>();
    <crate::settings::LayoutSettings as SettingsSection>::set_in(test_settings(), app.world_mut());

    app.world_mut().spawn(PrimaryWindow);
    let root = app.world_mut().spawn_empty().id();
    let remaining_tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1), ChildOf(root)))
        .id();
    let remaining_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(remaining_tab)))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        LastActivatedAt(1),
        ChildOf(remaining_pane),
    ));

    let closing_tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(2), ChildOf(root)))
        .id();
    let closing_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(2), ChildOf(closing_tab)))
        .id();
    let closing_stack = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(closing_pane)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();

    assert!(app.world().get_entity(closing_tab).is_err());
    assert!(app.world().get_entity(closing_stack).is_err());
    assert!(app.world().get_entity(remaining_tab).is_ok());
    assert!(app.world().get::<LastActivatedAt>(remaining_tab).unwrap().0 > 1);
}

#[test]
fn closing_last_stack_in_active_rightmost_tab_activates_left_neighbor_not_first() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        StackPlugin,
        crate::archive::ArchivePlugin,
    ))
    .add_message::<crate::TabLayoutSpawnRequest>()
    .add_message::<PageOpenRequest>()
    .add_message::<LauncherDismissRequest>();
    <crate::settings::LayoutSettings as SettingsSection>::set_in(test_settings(), app.world_mut());

    app.world_mut().spawn(PrimaryWindow);
    let root = app.world_mut().spawn_empty().id();
    let make_tab = |app: &mut App, ts: i64| -> Entity {
        let tab = app
            .world_mut()
            .spawn((Tab::default(), LastActivatedAt(ts), ChildOf(root)))
            .id();
        let pane = app
            .world_mut()
            .spawn((Pane, LastActivatedAt(ts), ChildOf(tab)))
            .id();
        app.world_mut()
            .spawn((Stack::default(), LastActivatedAt(ts), ChildOf(pane)));
        tab
    };
    let first = make_tab(&mut app, 1);
    let middle = make_tab(&mut app, 2);
    let active_rightmost = make_tab(&mut app, 3);

    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();

    assert!(app.world().get_entity(active_rightmost).is_err());
    let first_ts = app.world().get::<LastActivatedAt>(first).unwrap().0;
    let middle_ts = app.world().get::<LastActivatedAt>(middle).unwrap().0;
    assert_eq!(first_ts, 1, "first tab must not be re-activated");
    assert!(
        middle_ts > first_ts,
        "left neighbor (middle) must become most-recently-activated, not the first tab"
    );
}

#[test]
fn closing_only_stack_in_split_pane_closes_pane() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ClosePlugin,
    ))
    .add_message::<CloseTabRequest>()
    .add_message::<PageOpenRequest>()
    .add_message::<LauncherDismissRequest>();
    <crate::settings::LayoutSettings as SettingsSection>::set_in(test_settings(), app.world_mut());

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let split = app
        .world_mut()
        .spawn((
            PaneSplitBundle::from(crate::pane::PaneSplitDirection::Row),
            ChildOf(tab),
        ))
        .id();
    let active_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(2), ChildOf(split)))
        .id();
    let other_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(split)))
        .id();
    let original_stack = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(active_pane)))
        .id();
    let other_stack = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(other_pane)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);

    app.update();

    assert!(app.world().get_entity(split).is_ok());
    assert!(app.world().get_entity(active_pane).is_err());
    assert!(app.world().get_entity(other_pane).is_err());
    assert!(app.world().get_entity(original_stack).is_err());
    assert!(app.world().get_entity(other_stack).is_ok());
    assert_eq!(
        app.world()
            .get::<ChildOf>(other_stack)
            .map(Relationship::get),
        Some(split)
    );
    assert!(!app.world().entity(split).contains::<PaneSplit>());
}

#[test]
fn closing_stack_in_three_way_split_keeps_split_and_does_not_respawn_startup() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ClosePlugin,
    ))
    .add_message::<CloseTabRequest>()
    .add_message::<PageOpenRequest>()
    .add_message::<LauncherDismissRequest>();
    <crate::settings::LayoutSettings as SettingsSection>::set_in(test_settings(), app.world_mut());

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let split = app
        .world_mut()
        .spawn((
            PaneSplitBundle::from(crate::pane::PaneSplitDirection::Row),
            ChildOf(tab),
        ))
        .id();
    let active_pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(3), ChildOf(split)))
        .id();
    let p2 = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(2), ChildOf(split)))
        .id();
    let p3 = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(split)))
        .id();
    let active_stack = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(3), ChildOf(active_pane)))
        .id();
    let s2 = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(p2)))
        .id();
    let s3 = app
        .world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(p3)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);
    app.update();

    assert!(
        app.world().get_entity(active_pane).is_err(),
        "closed terminal pane is despawned"
    );
    assert!(
        app.world().get_entity(active_stack).is_err(),
        "closed terminal stack is despawned"
    );
    assert!(
        app.world().entity(split).contains::<PaneSplit>(),
        "a 3-way split must stay a split after one terminal closes (tree not corrupted)"
    );
    let children: Vec<Entity> = app
        .world()
        .get::<Children>(split)
        .expect("split has children")
        .iter()
        .collect();
    assert_eq!(children, vec![p2, p3], "exactly the two survivors remain");
    assert!(app.world().get_entity(s2).is_ok() && app.world().get_entity(s3).is_ok());
    let mut stacks = app.world_mut().query_filtered::<Entity, With<Stack>>();
    assert_eq!(
        stacks.iter(app.world()).count(),
        2,
        "no replacement startup (Vibe) stack spawned"
    );
    let reqs: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect();
    assert!(
        reqs.is_empty(),
        "closing a terminal in an N-ary split must not open the startup URL"
    );
}

#[test]
fn collapsing_nested_split_on_last_stack_close_preserves_pane_size_flex_grow() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ClosePlugin,
    ))
    .add_message::<CloseTabRequest>()
    .add_message::<PageOpenRequest>()
    .add_message::<LauncherDismissRequest>();
    <crate::settings::LayoutSettings as SettingsSection>::set_in(test_settings(), app.world_mut());

    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let root = app
        .world_mut()
        .spawn((
            PaneSplitBundle::from(crate::pane::PaneSplitDirection::Row),
            ChildOf(tab),
        ))
        .id();
    let nested = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: crate::pane::PaneSplitDirection::Column,
            },
            crate::pane::PaneSize { flex_grow: 2.5 },
            vmux_flex::Node {
                flex_grow: 2.5,
                flex_direction: vmux_flex::Direction::Column,
                ..Default::default()
            },
            ChildOf(root),
        ))
        .id();
    let right = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(root)))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(1), ChildOf(right)));
    let top = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(2), ChildOf(nested)))
        .id();
    let bottom = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(3), ChildOf(nested)))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(top)));
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(3), ChildOf(bottom)));

    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);
    app.update();

    assert!(app.world().get::<PaneSplit>(nested).is_none());
    assert_eq!(
        app.world()
            .get::<vmux_flex::Node>(nested)
            .unwrap()
            .flex_grow,
        2.5
    );
}
