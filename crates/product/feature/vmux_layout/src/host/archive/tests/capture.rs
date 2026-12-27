use std::collections::HashSet;
use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Command;
use bevy_window::PrimaryWindow;
use bevy_window::prelude::*;
use vmux_contract::WorkspaceKind;
use vmux_contract::{
    ArchivedPage, ArchivedPagePosition, ArchivedTabPage, PageArchiveRequest, PaneStep, SplitAxis,
};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{Active, PageMetadata, UnixMillis};

use super::super::ArchivePlugin;
use super::super::topology;
use super::fixture::Fixture;
use crate::TabLayoutSpawnRequest;
use crate::pane::{Pane, PaneId, PaneSize, PaneSplit, PaneSplitDirection};
use crate::presentation::Retiring;
use crate::space::{EffectiveStartupDir, Space, SpaceId};
use crate::stack::{CloseRequest, CloseStackReason, CloseStackRequest, Stack};
use crate::tab::{CloseTabRequest, Tab};

#[test]
fn captured_canonical_tab_survives_store_reload_with_empty_leaves_weights_and_selection() {
    let mut app = Fixture::new();
    app.add_plugins(vmux_ecs::PrimitivesPlugin)
        .register_type::<Name>();
    let space = app.world_mut().spawn((Space, SpaceId("s1".into()))).id();
    let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
    let root = app
        .world_mut()
        .spawn((
            Pane,
            PaneId("root".into()),
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    app.world_mut().spawn((
        Pane,
        PaneId("empty".into()),
        PaneSize { flex_grow: 3.0 },
        ChildOf(root),
    ));
    let nested = app
        .world_mut()
        .spawn((
            Pane,
            PaneId("nested".into()),
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
            PaneSize { flex_grow: 2.0 },
            ChildOf(root),
        ))
        .id();
    for (id, url, weight) in [
        ("first", "https://first.example", 2.0),
        ("second", "https://second.example", 1.0),
    ] {
        let leaf = app
            .world_mut()
            .spawn((
                Pane,
                PaneId(id.into()),
                PaneSize { flex_grow: weight },
                ChildOf(nested),
            ))
            .id();
        app.world_mut().spawn((
            Stack::default(),
            PageMetadata {
                url: url.into(),
                ..Default::default()
            },
            LastActivatedAt(1),
            ChildOf(leaf),
        ));
    }
    app.world_mut().write_message(CloseTabRequest { tab });
    app.update();
    let archive_root = app
        .world_mut()
        .query_filtered::<Entity, With<topology::TabGroup>>()
        .single(app.world())
        .unwrap();
    let mut entities = Vec::new();
    let mut pending = vec![archive_root];
    while let Some(entity) = pending.pop() {
        entities.push(entity);
        if let Some(children) = app.world().get::<Children>(entity) {
            pending.extend(children.iter());
        }
    }
    let directory = vmux_test::TestTempDir::new("vmux-layout-archive").unwrap();
    let path = directory.path().join("archive.ron");
    let mut save = moonshine_save::save::SaveWorld::default_into_file(&path);
    save.entities = moonshine_save::save::EntityFilter::allow(entities);
    moonshine_save::save::SaveCommand(save)
        .apply(app.world_mut())
        .unwrap();
    let mut restored = Fixture::new();
    restored.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        bevy_asset::AssetPlugin::default(),
    ));
    restored
        .add_plugins(vmux_ecs::PrimitivesPlugin)
        .register_type::<Name>();
    moonshine_save::load::LoadCommand(moonshine_save::load::LoadWorld::default_from_file(&path))
        .apply(restored.world_mut())
        .unwrap();
    restored.world_mut().spawn((Space, SpaceId("s1".into())));
    restored.dispatch_reopen();
    let panes = restored
        .world_mut()
        .query::<(Entity, &PaneId, &PaneSize, &vmux_flex::Node)>()
        .iter(restored.world())
        .map(|(entity, id, size, node)| (entity, id.0.clone(), size.flex_grow, node.flex_grow))
        .collect::<Vec<_>>();
    assert_eq!(panes.len(), 5);
    let empty = panes.iter().find(|(_, id, _, _)| id == "empty").unwrap();
    assert_eq!(empty.2, 3.0);
    assert_eq!(empty.3, 3.0);
    assert!(
        restored
            .world()
            .get::<Children>(empty.0)
            .is_none_or(|children| children.is_empty())
    );
    assert!(
        panes
            .iter()
            .any(|(_, id, weight, node)| id == "nested" && *weight == 2.0 && *node == 2.0)
    );
    let selected = restored
        .world_mut()
        .query::<(&PageMetadata, &LastActivatedAt)>()
        .iter(restored.world())
        .max_by_key(|(_, time)| time.0)
        .unwrap()
        .0
        .url
        .clone();
    assert_eq!(selected, "https://second.example");
    let urls = restored
        .drain_opens()
        .into_iter()
        .map(|open| open.url)
        .collect::<HashSet<_>>();
    assert_eq!(
        urls,
        HashSet::from([
            "https://first.example".into(),
            "https://second.example".into()
        ])
    );
    assert_eq!(
        restored
            .world_mut()
            .query::<&ArchivedPage>()
            .iter(restored.world())
            .count(),
        0
    );
}

#[test]
fn conflicting_legacy_group_retains_both_pages_and_refuses_live_allocation() {
    let mut app = Fixture::new();
    app.world_mut().spawn((Space, SpaceId("s1".into())));
    let closed_at = UnixMillis::now().0;
    for (index, weight) in [(0, 2.0), (1, 3.0)] {
        app.world_mut().spawn((
            ArchivedPage {
                url: format!("https://retained-{index}.example"),
                space_id: "s1".into(),
                closed_at,
                ..Default::default()
            },
            ArchivedTabPage {
                group_id: "conflict".into(),
                tab_name: "Retained".into(),
                tab_startup_dir: None,
                active: index == 1,
            },
            ArchivedPagePosition {
                leaf_pane_id: format!("leaf-{index}"),
                stack_index: 0,
                pane_path: vec![PaneStep {
                    split_id: "root".into(),
                    axis: SplitAxis::Row,
                    child_index: index,
                    flex_weights: vec![1.0, weight],
                }],
            },
        ));
    }
    app.dispatch_reopen();
    assert!(app.drain_opens().is_empty());
    assert_eq!(
        app.world_mut()
            .query::<&ArchivedPage>()
            .iter(app.world())
            .count(),
        2
    );
    assert_eq!(
        app.world_mut().query::<&Stack>().iter(app.world()).count(),
        0
    );
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, (With<topology::Root>, With<topology::InvalidTopology>)>()
            .iter(app.world())
            .count(),
        1
    );
}

#[test]
fn capture_spawns_archived_page() {
    let mut app = Fixture::new();
    app.world_mut()
        .resource_mut::<Messages<PageArchiveRequest>>()
        .write(PageArchiveRequest {
            source: None,
            url: "https://a.example".to_string(),
            title: "A".to_string(),
            space_id: "s".to_string(),
            launch: None,
            tab_index: None,
            leaf_pane_id: String::new(),
            stack_index: 0,
            pane_path: Vec::new(),
            workspace: Some(WorkspaceKind::Knowledge),
        });
    app.update();
    let mut q = app.world_mut().query::<(&ArchivedPage, &WorkspaceKind)>();
    let all: Vec<_> = q.iter(app.world()).collect();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].0.url, "https://a.example");
    assert_eq!(*all[0].1, WorkspaceKind::Knowledge);
}

#[test]
fn capture_skips_empty_url() {
    let mut app = Fixture::new();
    app.world_mut()
        .resource_mut::<Messages<PageArchiveRequest>>()
        .write(PageArchiveRequest {
            source: None,
            url: String::new(),
            title: String::new(),
            space_id: "s".to_string(),
            launch: None,
            tab_index: None,
            leaf_pane_id: String::new(),
            stack_index: 0,
            pane_path: Vec::new(),
            workspace: None,
        });
    app.update();
    let mut q = app.world_mut().query::<&ArchivedPage>();
    assert_eq!(q.iter(app.world()).count(), 0);
}

#[test]
fn capture_materializes_a_weighted_path_before_reopen() {
    let mut app = Fixture::new();
    app.world_mut().write_message(PageArchiveRequest {
        source: None,
        url: "https://a.example".into(),
        title: "A".into(),
        space_id: "s".into(),
        launch: None,
        tab_index: Some(0),
        leaf_pane_id: "leaf-1".into(),
        stack_index: 2,
        pane_path: vec![PaneStep {
            split_id: "root".into(),
            axis: SplitAxis::Row,
            child_index: 1,
            flex_weights: vec![1.0, 2.0],
        }],
        workspace: None,
    });
    app.update();
    let (page, parent, order) = app
        .world_mut()
        .query::<(&ArchivedPage, &ChildOf, &vmux_ecs::Order)>()
        .single(app.world())
        .unwrap();
    assert_eq!(page.url, "https://a.example");
    assert_eq!(order.0, 2);
    let leaf = parent.parent();
    assert_eq!(app.world().get::<topology::Id>(leaf).unwrap().0, "leaf-1");
    assert_eq!(app.world().get::<topology::Weight>(leaf).unwrap().0, 2.0);
    let split = app.world().get::<ChildOf>(leaf).unwrap().parent();
    assert_eq!(app.world().get::<topology::Id>(split).unwrap().0, "root");
    assert_eq!(app.world().get::<Children>(split).unwrap().len(), 2);
    assert_eq!(
        app.world_mut()
            .query::<&ArchivedPagePosition>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn maintain_enforces_cap_dropping_oldest() {
    let mut app = Fixture::new();
    let now = UnixMillis::now().0;
    for i in 0..(topology::Root::CAPACITY as i64 + 1) {
        app.world_mut()
            .spawn(Fixture::page(&format!("u{i}"), now - i));
    }
    app.update();
    let mut q = app.world_mut().query::<&ArchivedPage>();
    let urls: Vec<String> = q.iter(app.world()).map(|p| p.url.clone()).collect();
    assert_eq!(urls.len(), topology::Root::CAPACITY);
    let oldest = format!("u{}", topology::Root::CAPACITY);
    assert!(!urls.contains(&oldest));
}

#[test]
fn maintain_purges_expired() {
    let mut app = Fixture::new();
    let now = UnixMillis::now().0;
    app.world_mut().spawn(Fixture::page("fresh", now));
    app.world_mut()
        .spawn(Fixture::page("stale", now - topology::Root::TTL_MS - 1));
    app.update();
    let mut q = app.world_mut().query::<&ArchivedPage>();
    let urls: Vec<String> = q.iter(app.world()).map(|p| p.url.clone()).collect();
    assert_eq!(urls, vec!["fresh".to_string()]);
}

#[test]
fn close_request_archives_the_named_stack() {
    let mut app = Fixture::new();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "https://gone.example".to_string(),
                title: "Gone".to_string(),
                ..Default::default()
            },
            ChildOf(space),
        ))
        .id();
    app.request_close(stack);
    let reqs = app.drain_archive_reqs();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].url, "https://gone.example");
    assert_eq!(reqs[0].space_id, "s1");
}

#[test]
fn duplicate_close_requests_archive_the_stack_once() {
    let mut app = Fixture::new();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "https://gone.example".to_string(),
                ..Default::default()
            },
        ))
        .id();
    for _ in 0..3 {
        app.world_mut()
            .resource_mut::<Messages<CloseStackRequest>>()
            .write(CloseStackRequest {
                stack,
                reason: CloseStackReason::ByUser,
            });
    }

    app.update();

    assert_eq!(app.drain_archive_reqs().len(), 1);
}

#[test]
fn tidying_a_stack_never_reaches_the_reopen_list() {
    let mut app = Fixture::new();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "https://tidied.example".to_string(),
                ..Default::default()
            },
            ChildOf(space),
        ))
        .id();
    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack,
            reason: CloseStackReason::Tidying,
        });
    app.update();
    assert!(app.drain_archive_reqs().is_empty());
}

#[test]
fn close_request_skips_empty_url_stack() {
    let mut app = Fixture::new();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), PageMetadata::default()))
        .id();
    app.request_close(stack);
    assert!(app.drain_archive_reqs().is_empty());
}

#[test]
fn close_records_tab_index_of_closing_stack() {
    let mut app = Fixture::new();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    app.world_mut().spawn((Tab::default(), ChildOf(space)));
    let tab1 = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
    let pane = app.world_mut().spawn(ChildOf(tab1)).id();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "https://gone.example".to_string(),
                ..Default::default()
            },
            ChildOf(pane),
        ))
        .id();
    app.request_close(stack);
    let reqs = app.drain_archive_reqs();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].tab_index, Some(1));
}

#[test]
fn close_records_pane_path_and_leaf() {
    let mut app = Fixture::new();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
    let root = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            PaneId("root".to_string()),
            ChildOf(tab),
        ))
        .id();
    let leaf0 = app
        .world_mut()
        .spawn((
            Pane,
            PaneId("leaf0".to_string()),
            PaneSize { flex_grow: 1.0 },
            ChildOf(root),
        ))
        .id();
    let leaf1 = app
        .world_mut()
        .spawn((
            Pane,
            PaneId("leaf1".to_string()),
            PaneSize { flex_grow: 3.0 },
            ChildOf(root),
        ))
        .id();
    let _ = leaf0;
    app.world_mut().spawn((Stack::default(), ChildOf(leaf1)));
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "https://z.example".to_string(),
                ..Default::default()
            },
            ChildOf(leaf1),
        ))
        .id();
    app.request_close(stack);
    let reqs = app.drain_archive_reqs();
    assert_eq!(reqs.len(), 1);
    let req = &reqs[0];
    assert_eq!(req.leaf_pane_id, "leaf1");
    assert_eq!(req.stack_index, 1);
    assert_eq!(req.pane_path.len(), 1);
    assert_eq!(req.pane_path[0].split_id, "root");
    assert_eq!(req.pane_path[0].child_index, 1);
    assert_eq!(req.pane_path[0].flex_weights, vec![1.0, 3.0]);
    assert!(matches!(req.pane_path[0].axis, SplitAxis::Row));
}

#[test]
fn closing_an_inactive_stack_archives_it_and_not_the_active_one() {
    let mut app = Fixture::closing();
    let (inactive, active) = app.spawn_inactive_and_active_stacks();

    app.world_mut()
        .resource_mut::<Messages<CloseStackRequest>>()
        .write(CloseStackRequest {
            stack: inactive,
            reason: CloseStackReason::ByUser,
        });
    app.update();
    app.update();

    assert!(app.world().get_entity(inactive).is_err());
    assert!(app.world().get_entity(active).is_ok());
    assert_eq!(
        app.archived_urls(),
        vec!["https://inactive.example".to_string()]
    );
}

#[test]
fn close_command_archives_the_active_stack_before_the_successor_retires_it() {
    let mut app = Fixture::closing();
    let (inactive, active) = app.spawn_inactive_and_active_stacks();

    app.world_mut()
        .resource_mut::<Messages<CloseRequest>>()
        .write(CloseRequest);
    app.update();
    app.update();

    assert!(app.world().get_entity(active).is_ok());
    assert_eq!(
        app.archived_urls(),
        vec!["https://active.example".to_string()]
    );

    app.world_mut().spawn((
        crate::cef::Browser,
        vmux_ecs::page::PageReady {},
        vmux_ecs::PagePresented,
        crate::hosted_page::SurfacePresentationReady,
        ChildOf(inactive),
    ));
    for _ in 0..3 {
        app.update();
    }

    assert!(app.world().get_entity(active).is_err());
}

#[test]
fn close_tab_archives_every_stack_in_one_group() {
    let mut app = App::new();
    app.add_plugins(ArchivePlugin)
        .add_message::<TabLayoutSpawnRequest>();
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string()), Active))
        .id();
    app.world_mut()
        .spawn((Tab::default(), LastActivatedAt(1), ChildOf(space)));
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "Work".to_string(),
                startup_dir: Some("/tmp/work".to_string()),
            },
            LastActivatedAt(2),
            Active,
            ChildOf(space),
        ))
        .id();
    let root = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            PaneId("root".to_string()),
            ChildOf(tab),
        ))
        .id();
    let left = app
        .world_mut()
        .spawn((
            Pane,
            PaneId("left".to_string()),
            PaneSize { flex_grow: 1.0 },
            ChildOf(root),
        ))
        .id();
    let right = app
        .world_mut()
        .spawn((
            Pane,
            PaneId("right".to_string()),
            PaneSize { flex_grow: 2.0 },
            ChildOf(root),
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata {
            url: "https://left.example".to_string(),
            ..Default::default()
        },
        LastActivatedAt(3),
        ChildOf(left),
    ));
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata {
            url: "https://right.example".to_string(),
            ..Default::default()
        },
        LastActivatedAt(4),
        ChildOf(right),
    ));
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata::default(),
        LastActivatedAt(2),
        ChildOf(left),
    ));
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata {
            url: "https://retiring.example".to_string(),
            ..Default::default()
        },
        LastActivatedAt(5),
        Retiring,
        ChildOf(right),
    ));
    app.world_mut()
        .resource_mut::<Messages<CloseTabRequest>>()
        .write(CloseTabRequest { tab });

    app.update();

    assert!(app.world().get_entity(tab).is_err());
    let roots = app
        .world_mut()
        .query_filtered::<Entity, With<topology::TabGroup>>()
        .iter(app.world())
        .collect::<Vec<_>>();
    assert_eq!(roots.len(), 1);
    let archive_root = roots[0];
    assert_eq!(
        app.world().get::<Name>(archive_root).unwrap().as_str(),
        "Work"
    );
    assert_eq!(
        app.world()
            .get::<topology::TabDirectory>(archive_root)
            .unwrap()
            .0
            .as_deref(),
        Some("/tmp/work")
    );
    let archived = app
        .world_mut()
        .query::<(&ArchivedPage, &ChildOf, Has<Active>)>()
        .iter(app.world())
        .map(|(page, parent, active)| (page.url.clone(), parent.parent(), active))
        .collect::<Vec<_>>();
    assert_eq!(archived.len(), 3);
    assert!(
        archived
            .iter()
            .all(|entry| entry.0 != "https://retiring.example")
    );
    assert_eq!(archived.iter().filter(|entry| entry.2).count(), 1);
    assert!(
        archived
            .iter()
            .any(|entry| entry.0 == "https://right.example" && entry.2)
    );
    let empty = archived.iter().find(|entry| entry.0.is_empty()).unwrap().1;
    assert_eq!(app.world().get::<topology::Id>(empty).unwrap().0, "left");
    assert_eq!(
        app.world_mut()
            .query::<&ArchivedPagePosition>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn closing_last_two_tabs_same_frame_requests_one_replacement() {
    let mut app = App::new();
    app.add_plugins(ArchivePlugin)
        .add_message::<TabLayoutSpawnRequest>();
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string()), Active))
        .id();
    app.world_mut()
        .entity_mut(space)
        .insert(EffectiveStartupDir(Some(PathBuf::from("/tmp"))));
    let first = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(2), Active, ChildOf(space)))
        .id();
    let second = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1), ChildOf(space)))
        .id();
    app.world_mut()
        .resource_mut::<Messages<CloseTabRequest>>()
        .write(CloseTabRequest { tab: first });
    app.world_mut()
        .resource_mut::<Messages<CloseTabRequest>>()
        .write(CloseTabRequest { tab: second });

    app.update();

    assert!(app.world().get_entity(first).is_err());
    assert!(app.world().get_entity(second).is_err());
    let requests: Vec<TabLayoutSpawnRequest> = app
        .world_mut()
        .resource_mut::<Messages<TabLayoutSpawnRequest>>()
        .drain()
        .collect();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].space, space);
    assert_eq!(requests[0].startup_dir, None);
    assert!(requests[0].focus);
}
