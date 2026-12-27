use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_window::PrimaryWindow;
use bevy_window::prelude::*;
use vmux_cef::prelude::HostWindow;
use vmux_contract::WorkspaceKind;
use vmux_contract::store::PageRestore;
use vmux_contract::terminal::TerminalLaunch;
use vmux_contract::{ArchivedPage, ArchivedPagePosition, ArchivedTabPage, PaneStep, SplitAxis};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{Active, PageMetadata, PageOpenTarget, UnixMillis};

use super::super::reopen::ReopenClosedPage;
use super::fixture::Fixture;
use crate::pane::{Pane, PaneId, PaneSize, PaneSplit, PaneSplitDirection};
use crate::presentation::Retiring;
use crate::space::{CurrentSpace, Space, SpaceId};
use crate::stack::Stack;
use crate::tab::Tab;

#[test]
fn reopen_burst_is_coalesced_and_fully_consumed_in_the_input_frame() {
    let mut app = Fixture::new();
    app.world_mut().spawn((Space, SpaceId("s1".into())));
    let now = UnixMillis::now().0;
    for (url, closed_at) in [
        ("https://older.example", now),
        ("https://newer.example", now + 1),
    ] {
        app.world_mut().spawn(ArchivedPage {
            url: url.into(),
            space_id: "s1".into(),
            closed_at,
            ..Default::default()
        });
    }
    for _ in 0..3 {
        app.world_mut().write_message(ReopenClosedPage);
    }
    app.update();
    let opens = app.drain_opens();
    assert_eq!(opens.len(), 1);
    assert_eq!(opens[0].url, "https://newer.example");
    app.update();
    assert!(app.drain_opens().is_empty());
    assert_eq!(
        app.world_mut()
            .query::<&ArchivedPage>()
            .iter(app.world())
            .count(),
        1
    );
}

#[test]
fn reopening_an_old_leaf_under_a_retiring_tab_uses_a_live_new_tab() {
    let mut app = Fixture::new();
    let space = app.world_mut().spawn((Space, SpaceId("s1".into()))).id();
    let retiring = app
        .world_mut()
        .spawn((Tab::default(), Retiring, ChildOf(space)))
        .id();
    let leaf = app
        .world_mut()
        .spawn((Pane, PaneId("old".into()), ChildOf(retiring)))
        .id();
    app.world_mut().spawn((
        ArchivedPage {
            url: "https://retained.example".into(),
            space_id: "s1".into(),
            closed_at: UnixMillis::now().0,
            ..Default::default()
        },
        ArchivedPagePosition {
            leaf_pane_id: "old".into(),
            ..Default::default()
        },
    ));
    app.dispatch_reopen();
    let opens = app.drain_opens();
    let PageOpenTarget::Stack(stack) = opens[0].target else {
        panic!("explicit restored stack");
    };
    let live_leaf = app.world().get::<ChildOf>(stack).unwrap().parent();
    assert_ne!(live_leaf, leaf);
    let live_tab = app.world().get::<ChildOf>(live_leaf).unwrap().parent();
    assert_ne!(live_tab, retiring);
    assert!(app.world().get::<Retiring>(live_tab).is_none());
}

#[test]
fn reopen_targets_materialized_stack() {
    let mut app = Fixture::new();
    app.world_mut().spawn((Space, SpaceId("s1".to_string())));
    app.world_mut().spawn((
        ArchivedPage {
            url: "vmux://terminal/".to_string(),
            space_id: "s1".to_string(),
            closed_at: UnixMillis::now().0 + 5,
            ..Default::default()
        },
        WorkspaceKind::Knowledge,
    ));

    app.dispatch_reopen();
    let opens = app.drain_opens();
    assert_eq!(opens.len(), 1);
    let PageOpenTarget::Stack(stack) = opens[0].target else {
        panic!("reopened page must target a stack");
    };
    assert!(app.world().get::<Stack>(stack).is_some());
    assert!(app.world().get::<PageRestore>(stack).is_some());
    assert_eq!(
        app.world().get::<WorkspaceKind>(stack),
        Some(&WorkspaceKind::Knowledge)
    );
}

#[test]
fn reopen_tab_group_restores_panes_and_stacks_together() {
    let mut app = Fixture::new();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    app.world_mut().spawn((
        Tab {
            name: "Existing".to_string(),
            startup_dir: None,
        },
        ChildOf(space),
    ));
    let closed_at = UnixMillis::now().0 + 10;
    for (url, leaf, stack_index, child_index, active) in [
        ("https://left-1.example", "left", 0, 0, false),
        ("https://left-2.example", "left", 1, 0, false),
        ("", "left", 2, 0, false),
        ("https://right.example", "right", 0, 1, true),
    ] {
        app.world_mut().spawn((
            ArchivedPage {
                url: url.to_string(),
                space_id: "s1".to_string(),
                closed_at,
                tab_index: Some(1),
                ..Default::default()
            },
            ArchivedPagePosition {
                leaf_pane_id: leaf.to_string(),
                stack_index,
                pane_path: vec![PaneStep {
                    split_id: "root".to_string(),
                    axis: SplitAxis::Row,
                    child_index,
                    flex_weights: vec![1.0, 2.0],
                }],
            },
            ArchivedTabPage {
                group_id: "group-1".to_string(),
                tab_name: "Recovered".to_string(),
                tab_startup_dir: Some("/tmp/recovered".to_string()),
                active,
            },
        ));
    }

    app.dispatch_reopen();

    let tabs: Vec<Entity> = app
        .world_mut()
        .query_filtered::<Entity, With<Tab>>()
        .iter(app.world())
        .collect();
    assert_eq!(tabs.len(), 2);
    let recovered = tabs
        .into_iter()
        .find(|entity| {
            app.world()
                .get::<Tab>(*entity)
                .is_some_and(|tab| tab.name == "Recovered")
        })
        .expect("recovered tab");
    let recovered_tab = app.world().get::<Tab>(recovered).unwrap();
    assert_eq!(recovered_tab.startup_dir.as_deref(), Some("/tmp/recovered"));
    let space_tabs: Vec<Entity> = app
        .world()
        .get::<Children>(space)
        .unwrap()
        .iter()
        .filter(|entity| app.world().get::<Tab>(*entity).is_some())
        .collect();
    assert_eq!(space_tabs[1], recovered);
    let root = app
        .world_mut()
        .query::<(Entity, &PaneId)>()
        .iter(app.world())
        .find(|(_, id)| id.0 == "root")
        .map(|(entity, _)| entity)
        .expect("root pane");
    assert_eq!(
        app.world()
            .get::<ChildOf>(root)
            .map(|parent| parent.parent()),
        Some(recovered)
    );
    assert_eq!(
        app.world()
            .get::<PaneSplit>(root)
            .map(|split| split.direction),
        Some(PaneSplitDirection::Row)
    );
    assert!(
        app.world()
            .get::<LastActivatedAt>(root)
            .is_some_and(|activated| activated.0 > 0)
    );
    for (leaf_id, expected_urls) in [
        (
            "left",
            vec![
                "https://left-1.example".to_string(),
                "https://left-2.example".to_string(),
                String::new(),
            ],
        ),
        ("right", vec!["https://right.example".to_string()]),
    ] {
        let leaf = app
            .world_mut()
            .query::<(Entity, &PaneId)>()
            .iter(app.world())
            .find(|(_, id)| id.0 == leaf_id)
            .map(|(entity, _)| entity)
            .expect("leaf pane");
        let expected_flex = if leaf_id == "left" { 1.0 } else { 2.0 };
        assert_eq!(
            app.world().get::<PaneSize>(leaf).map(|size| size.flex_grow),
            Some(expected_flex)
        );
        let urls: Vec<String> = app
            .world()
            .get::<Children>(leaf)
            .unwrap()
            .iter()
            .filter_map(|stack| app.world().get::<PageMetadata>(stack))
            .map(|metadata| metadata.url.clone())
            .collect();
        assert_eq!(urls, expected_urls);
        if leaf_id == "right" {
            assert!(
                app.world()
                    .get::<LastActivatedAt>(leaf)
                    .is_some_and(|activated| activated.0 > 0)
            );
            let active_stack = app
                .world()
                .get::<Children>(leaf)
                .unwrap()
                .iter()
                .find(|stack| {
                    app.world()
                        .get::<PageMetadata>(*stack)
                        .is_some_and(|metadata| metadata.url == "https://right.example")
                })
                .expect("active stack");
            assert!(
                app.world()
                    .get::<LastActivatedAt>(active_stack)
                    .is_some_and(|activated| activated.0 > 0)
            );
        }
    }
    assert_eq!(
        app.world_mut()
            .query::<(&Stack, &LastActivatedAt)>()
            .iter(app.world())
            .filter(|(_, activated)| activated.0 > 0)
            .count(),
        1
    );
    assert_eq!(app.drain_opens().len(), 3);
    assert_eq!(
        app.world_mut()
            .query::<&ArchivedPage>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn reopen_web_opens_in_origin_space_and_consumes_entry() {
    let mut app = Fixture::new();
    app.world_mut().spawn((Space, SpaceId("s1".to_string())));
    app.world_mut().spawn(ArchivedPage {
        url: "https://a.example".to_string(),
        title: "A".to_string(),
        space_id: "s1".to_string(),
        closed_at: UnixMillis::now().0 + 5,
        launch: None,
        tab_index: None,
    });
    app.dispatch_reopen();

    let opens = app.drain_opens();
    assert_eq!(opens.len(), 1);
    assert_eq!(opens[0].url, "https://a.example");
    assert!(matches!(opens[0].target, PageOpenTarget::Stack(_)));
    let mut q = app.world_mut().query::<&ArchivedPage>();
    assert_eq!(q.iter(app.world()).count(), 0);
    let mut metas = app.world_mut().query::<(&Stack, &PageMetadata)>();
    assert!(
        metas
            .iter(app.world())
            .any(|(_, m)| m.url == "https://a.example")
    );
}

#[test]
fn reopen_prefers_the_focused_windows_view_of_the_origin_space() {
    let mut app = Fixture::new();
    let primary_window = app
        .world_mut()
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .single(app.world())
        .unwrap();
    let secondary_window = app.world_mut().spawn(Window::default()).id();
    app.world_mut().entity_mut(secondary_window).insert(Active);
    let primary_root = app
        .world_mut()
        .spawn((
            HostWindow(primary_window),
            crate::window::WindowHost(primary_window),
        ))
        .id();
    let secondary_root = app
        .world_mut()
        .spawn((
            HostWindow(secondary_window),
            crate::window::WindowHost(secondary_window),
        ))
        .id();
    let primary_space = app
        .world_mut()
        .spawn((Space, SpaceId("shared".to_string()), ChildOf(primary_root)))
        .id();
    let secondary_space = app
        .world_mut()
        .spawn((
            Space,
            SpaceId("shared".to_string()),
            ChildOf(secondary_root),
        ))
        .id();
    app.world_mut().spawn(ArchivedPage {
        url: "https://focused.example".to_string(),
        space_id: "shared".to_string(),
        closed_at: UnixMillis::now().0 + 5,
        ..Default::default()
    });

    app.dispatch_reopen();

    let tab_parents: Vec<Entity> = app
        .world_mut()
        .query_filtered::<&ChildOf, With<Tab>>()
        .iter(app.world())
        .map(ChildOf::parent)
        .collect();
    assert!(tab_parents.contains(&secondary_space));
    assert!(!tab_parents.contains(&primary_space));
}

#[test]
fn reopen_picks_newest_first() {
    let mut app = Fixture::new();
    app.world_mut().spawn((Space, SpaceId("s1".to_string())));
    app.world_mut().spawn(ArchivedPage {
        url: "https://old.example".to_string(),
        title: String::new(),
        space_id: "s1".to_string(),
        closed_at: UnixMillis::now().0 + 1,
        launch: None,
        tab_index: None,
    });
    app.world_mut().spawn(ArchivedPage {
        url: "https://new.example".to_string(),
        title: String::new(),
        space_id: "s1".to_string(),
        closed_at: UnixMillis::now().0 + 2,
        launch: None,
        tab_index: None,
    });
    app.dispatch_reopen();
    let opens = app.drain_opens();
    assert_eq!(opens.len(), 1);
    assert_eq!(opens[0].url, "https://new.example");
}

#[test]
fn reopen_terminal_respawns_at_cwd() {
    let mut app = Fixture::new();
    app.world_mut().spawn((Space, SpaceId("s1".to_string())));
    app.world_mut().spawn(ArchivedPage {
        url: "vmux://terminal/".to_string(),
        title: String::new(),
        space_id: "s1".to_string(),
        closed_at: UnixMillis::now().0 + 5,
        launch: Some(TerminalLaunch {
            command: "/bin/zsh".to_string(),
            args: vec![],
            cwd: "/work".to_string(),
            env: vec![],
        }),
        tab_index: None,
    });
    app.dispatch_reopen();
    let opens = app.drain_opens();
    assert_eq!(opens.len(), 1);
    let PageOpenTarget::Stack(stack) = opens[0].target else {
        panic!("reopened page must target a stack");
    };
    assert_eq!(
        app.world().get::<TerminalLaunch>(stack).unwrap().cwd,
        "/work"
    );
    assert!(app.world().get::<PageRestore>(stack).is_some());
}

#[test]
fn reopen_empty_archive_is_noop() {
    let mut app = Fixture::new();
    app.world_mut().spawn((Space, SpaceId("s1".to_string())));
    app.dispatch_reopen();
    assert!(app.drain_opens().is_empty());
}

#[test]
fn reopen_falls_back_to_active_space_when_origin_gone() {
    let mut app = Fixture::new();
    let active = app
        .world_mut()
        .spawn((Space, SpaceId("active".to_string())))
        .id();
    app.world_mut().entity_mut(active).insert(CurrentSpace);
    app.world_mut().spawn(ArchivedPage {
        url: "https://x.example".to_string(),
        title: String::new(),
        space_id: "ghost".to_string(),
        closed_at: UnixMillis::now().0 + 5,
        launch: None,
        tab_index: None,
    });
    app.dispatch_reopen();
    let opens = app.drain_opens();
    assert_eq!(opens.len(), 1);
    let mut tabs = app.world_mut().query::<(&Tab, &ChildOf)>();
    assert!(tabs.iter(app.world()).any(|(_, co)| co.get() == active));
}

#[test]
fn reopen_restores_tab_at_original_index() {
    let mut app = Fixture::new();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    let t0 = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
    let t1 = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
    app.world_mut().spawn(ArchivedPage {
        url: "https://z.example".to_string(),
        title: String::new(),
        space_id: "s1".to_string(),
        closed_at: UnixMillis::now().0 + 5,
        launch: None,
        tab_index: Some(0),
    });
    app.dispatch_reopen();

    let tabs_q = app.world().entity(space).get::<Children>().unwrap();
    let tab_order: Vec<Entity> = tabs_q.iter().collect();
    assert_eq!(tab_order.len(), 3);
    assert_ne!(tab_order[0], t0);
    assert_ne!(tab_order[0], t1);
    assert_eq!(tab_order[1], t0);
    assert_eq!(tab_order[2], t1);
}

#[test]
fn reopen_appends_when_origin_space_gone() {
    let mut app = Fixture::new();
    let active = app
        .world_mut()
        .spawn((Space, SpaceId("active".to_string())))
        .id();
    app.world_mut().entity_mut(active).insert(CurrentSpace);
    let t0 = app
        .world_mut()
        .spawn((Tab::default(), ChildOf(active)))
        .id();
    let t1 = app
        .world_mut()
        .spawn((Tab::default(), ChildOf(active)))
        .id();
    app.world_mut().spawn(ArchivedPage {
        url: "https://z.example".to_string(),
        title: String::new(),
        space_id: "ghost".to_string(),
        closed_at: UnixMillis::now().0 + 5,
        launch: None,
        tab_index: Some(0),
    });
    app.dispatch_reopen();

    let tabs_q = app.world().entity(active).get::<Children>().unwrap();
    let tab_order: Vec<Entity> = tabs_q.iter().collect();
    assert_eq!(tab_order.len(), 3);
    assert_eq!(tab_order[0], t0);
    assert_eq!(tab_order[1], t1);
    assert_ne!(tab_order[2], t0);
    assert_ne!(tab_order[2], t1);
}

#[test]
fn reopen_without_position_recreates_tab() {
    let mut app = Fixture::new();
    app.world_mut().spawn((Space, SpaceId("s1".to_string())));
    app.world_mut().spawn(ArchivedPage {
        url: "https://a.example".to_string(),
        space_id: "s1".to_string(),
        closed_at: UnixMillis::now().0 + 5,
        ..Default::default()
    });
    app.dispatch_reopen();
    let opens = app.drain_opens();
    assert_eq!(opens.len(), 1);
    let mut tabs = app.world_mut().query::<&Tab>();
    assert_eq!(tabs.iter(app.world()).count(), 1, "a tab was recreated");
}
