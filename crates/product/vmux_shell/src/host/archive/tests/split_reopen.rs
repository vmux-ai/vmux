use bevy_ecs::prelude::*;
use vmux_contract::{ArchivedPage, ArchivedPagePosition, PaneStep, SplitAxis};
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{PageMetadata, UnixMillis};

use super::fixture::Fixture;
use crate::pane::{Pane, PaneBundle, PaneId, PaneSplit, PaneSplitBundle, PaneSplitDirection};
use crate::space::{Space, SpaceId};
use crate::stack::{CloseStackReason, CloseStackRequest, Stack};
use crate::tab::Tab;

#[test]
fn reopen_into_surviving_leaf_pane_at_index() {
    let mut app = Fixture::new();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
    let leaf = app
        .world_mut()
        .spawn((Pane, PaneId("leaf-A".to_string()), ChildOf(tab)))
        .id();
    app.world_mut().spawn((Stack::default(), ChildOf(leaf)));
    app.world_mut().spawn((
        ArchivedPage {
            url: "https://z.example".to_string(),
            space_id: "s1".to_string(),
            closed_at: UnixMillis::now().0 + 5,
            ..Default::default()
        },
        ArchivedPagePosition {
            leaf_pane_id: "leaf-A".to_string(),
            stack_index: 0,
            pane_path: Vec::new(),
        },
    ));
    app.dispatch_reopen();

    let children = app.world().entity(leaf).get::<Children>().unwrap();
    let stacks: Vec<Entity> = children
        .iter()
        .filter(|&e| app.world().entity(e).contains::<Stack>())
        .collect();
    assert_eq!(stacks.len(), 2, "stack added into the existing leaf pane");
    let opens = app.drain_opens();
    assert_eq!(opens.len(), 1);
    assert_eq!(opens[0].url, "https://z.example");
}

#[test]
fn reopen_readds_leaf_under_surviving_split() {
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
    app.world_mut()
        .spawn((Pane, PaneId("survivor".to_string()), ChildOf(root)));
    app.world_mut().spawn((
        ArchivedPage {
            url: "https://z".to_string(),
            space_id: "s1".to_string(),
            closed_at: UnixMillis::now().0 + 5,
            ..Default::default()
        },
        ArchivedPagePosition {
            leaf_pane_id: "gone-leaf".to_string(),
            stack_index: 0,
            pane_path: vec![PaneStep {
                split_id: "root".to_string(),
                axis: SplitAxis::Row,
                child_index: 1,
                flex_weights: vec![1.0, 1.0],
            }],
        },
    ));
    app.dispatch_reopen();

    let root_children = app.world().entity(root).get::<Children>().unwrap();
    let panes: Vec<Entity> = root_children
        .iter()
        .filter(|&e| app.world().entity(e).contains::<Pane>())
        .collect();
    assert_eq!(
        panes.len(),
        2,
        "reopened leaf re-added under surviving split"
    );
    let has_stack = panes.iter().any(|&p| {
        app.world()
            .entity(p)
            .get::<Children>()
            .map(|c| c.iter().any(|e| app.world().entity(e).contains::<Stack>()))
            .unwrap_or(false)
    });
    assert!(has_stack);
    assert_eq!(app.drain_opens().len(), 1);
}

#[test]
fn reopen_reconstructs_collapsed_split_level() {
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
    app.world_mut()
        .spawn((Pane, PaneId("root-leaf".to_string()), ChildOf(root)));
    app.world_mut().spawn((
        ArchivedPage {
            url: "https://z".to_string(),
            space_id: "s1".to_string(),
            closed_at: UnixMillis::now().0 + 5,
            ..Default::default()
        },
        ArchivedPagePosition {
            leaf_pane_id: "deep-leaf".to_string(),
            stack_index: 0,
            pane_path: vec![
                PaneStep {
                    split_id: "root".to_string(),
                    axis: SplitAxis::Row,
                    child_index: 1,
                    flex_weights: vec![1.0, 1.0],
                },
                PaneStep {
                    split_id: "nested".to_string(),
                    axis: SplitAxis::Column,
                    child_index: 0,
                    flex_weights: vec![1.0, 1.0],
                },
            ],
        },
    ));
    app.dispatch_reopen();

    let mut ids = app.world_mut().query::<&PaneId>();
    let recreated_nested = ids.iter(app.world()).any(|id| id.0 == "nested");
    assert!(recreated_nested, "nested split recreated by id");
    let stack_count = app.world_mut().query::<&Stack>().iter(app.world()).count();
    assert_eq!(stack_count, 1);
    assert_eq!(app.drain_opens().len(), 1);
}

#[test]
fn reopen_focuses_restored_stack_and_ancestors() {
    let mut app = Fixture::new();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
    let leaf = app
        .world_mut()
        .spawn((Pane, PaneId("leaf-A".to_string()), ChildOf(tab)))
        .id();
    app.world_mut().spawn((
        ArchivedPage {
            url: "https://z".to_string(),
            space_id: "s1".to_string(),
            closed_at: UnixMillis::now().0 + 5,
            ..Default::default()
        },
        ArchivedPagePosition {
            leaf_pane_id: "leaf-A".to_string(),
            stack_index: 0,
            pane_path: Vec::new(),
        },
    ));
    app.dispatch_reopen();
    assert!(app.world().entity(leaf).get::<LastActivatedAt>().is_some());
    assert!(app.world().entity(tab).get::<LastActivatedAt>().is_some());
}

#[test]
fn reopen_focus_propagates_through_reattached_splits() {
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
    let mid = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
            PaneId("mid".to_string()),
            ChildOf(root),
        ))
        .id();
    app.world_mut().spawn((
        ArchivedPage {
            url: "https://z".to_string(),
            space_id: "s1".to_string(),
            closed_at: UnixMillis::now().0 + 5,
            ..Default::default()
        },
        ArchivedPagePosition {
            leaf_pane_id: "leaf-deep".to_string(),
            stack_index: 0,
            pane_path: vec![
                PaneStep {
                    split_id: "root".to_string(),
                    axis: SplitAxis::Row,
                    child_index: 1,
                    flex_weights: vec![1.0, 1.0],
                },
                PaneStep {
                    split_id: "mid".to_string(),
                    axis: SplitAxis::Column,
                    child_index: 1,
                    flex_weights: vec![1.0, 1.0],
                },
            ],
        },
    ));
    app.dispatch_reopen();
    assert!(
        app.world().entity(mid).get::<LastActivatedAt>().is_some(),
        "reattached intermediate split is activated through the restored chain"
    );
}

#[test]
fn reopen_stale_leaf_id_that_is_now_split_uses_descendant_leaf() {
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
    let promoted = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
            PaneId("old-leaf".to_string()),
            ChildOf(root),
        ))
        .id();
    let survivor = app
        .world_mut()
        .spawn((Pane, PaneId("survivor".to_string()), ChildOf(promoted)))
        .id();
    app.world_mut().spawn((Stack::default(), ChildOf(survivor)));
    app.world_mut().spawn((
        ArchivedPage {
            url: "https://reopened.example".to_string(),
            space_id: "s1".to_string(),
            closed_at: UnixMillis::now().0 + 5,
            ..Default::default()
        },
        ArchivedPagePosition {
            leaf_pane_id: "old-leaf".to_string(),
            stack_index: 0,
            pane_path: vec![PaneStep {
                split_id: "root".to_string(),
                axis: SplitAxis::Row,
                child_index: 0,
                flex_weights: vec![1.0],
            }],
        },
    ));

    app.dispatch_reopen();

    let reopened = app
        .world_mut()
        .query::<(Entity, &PageMetadata)>()
        .iter(app.world())
        .find(|(_, metadata)| metadata.url == "https://reopened.example")
        .map(|(entity, _)| entity)
        .expect("reopened stack");
    let parent = app.world().get::<ChildOf>(reopened).unwrap().parent();
    assert_eq!(parent, survivor);
    assert!(app.world().get::<PaneSplit>(parent).is_none());
    assert!(
        app.world()
            .get::<Children>(promoted)
            .is_some_and(|children| !children.contains(&reopened))
    );
}

#[test]
fn reopen_resplits_collapsed_two_pane() {
    let mut app = Fixture::new();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
    let root = app
        .world_mut()
        .spawn((Pane, PaneId("root".to_string()), ChildOf(tab)))
        .id();
    let survivor_stack = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(root)))
        .id();
    app.world_mut().spawn((
        ArchivedPage {
            url: "https://z".to_string(),
            space_id: "s1".to_string(),
            closed_at: UnixMillis::now().0 + 5,
            ..Default::default()
        },
        ArchivedPagePosition {
            leaf_pane_id: "paneR".to_string(),
            stack_index: 0,
            pane_path: vec![PaneStep {
                split_id: "root".to_string(),
                axis: SplitAxis::Row,
                child_index: 1,
                flex_weights: vec![1.0, 1.0],
            }],
        },
    ));
    app.dispatch_reopen();

    assert!(
        app.world().entity(root).get::<PaneSplit>().is_some(),
        "root was re-split"
    );
    let panes: Vec<Entity> = app
        .world()
        .entity(root)
        .get::<Children>()
        .unwrap()
        .iter()
        .filter(|&e| app.world().entity(e).contains::<Pane>())
        .collect();
    assert_eq!(panes.len(), 2, "two panes under the restored split");
    let total_stacks = app.world_mut().query::<&Stack>().iter(app.world()).count();
    assert_eq!(total_stacks, 2);
    let survivor_pane = app
        .world()
        .entity(survivor_stack)
        .get::<ChildOf>()
        .unwrap()
        .parent();
    assert!(
        panes.contains(&survivor_pane),
        "survivor re-homed into a pane"
    );
    assert_eq!(app.drain_opens().len(), 1);
}

#[test]
fn reopen_reconstructs_collapsed_outer_split_around_surviving_split() {
    let mut app = Fixture::closing();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
    let outer = app
        .world_mut()
        .spawn((
            PaneSplitBundle::from(PaneSplitDirection::Row),
            PaneId("outer".to_string()),
            ChildOf(tab),
        ))
        .id();
    let pane_a = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            PaneId("pane-a".to_string()),
            ChildOf(outer),
        ))
        .id();
    let stack_a = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "https://a.example".to_string(),
                ..Default::default()
            },
            ChildOf(pane_a),
        ))
        .id();
    let inner = app
        .world_mut()
        .spawn((
            PaneSplitBundle::from(PaneSplitDirection::Column),
            PaneId("inner".to_string()),
            ChildOf(outer),
        ))
        .id();
    let pane_b = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            PaneId("pane-b".to_string()),
            ChildOf(inner),
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata {
            url: "https://b.example".to_string(),
            ..Default::default()
        },
        ChildOf(pane_b),
    ));
    let pane_c = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            PaneId("pane-c".to_string()),
            ChildOf(inner),
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata {
            url: "https://c.example".to_string(),
            ..Default::default()
        },
        ChildOf(pane_c),
    ));

    app.world_mut().write_message(CloseStackRequest {
        stack: stack_a,
        reason: CloseStackReason::ByUser,
    });
    app.update();
    app.update();

    assert_eq!(
        app.world().get::<PaneSplit>(outer).unwrap().direction,
        PaneSplitDirection::Column
    );
    let collapsed: Vec<Entity> = app
        .world()
        .get::<Children>(outer)
        .unwrap()
        .iter()
        .filter(|&entity| app.world().get::<Pane>(entity).is_some())
        .collect();
    assert_eq!(collapsed, vec![pane_b, pane_c]);

    app.dispatch_reopen();

    assert_eq!(
        app.world().get::<PaneSplit>(outer).unwrap().direction,
        PaneSplitDirection::Row
    );
    let restored: Vec<Entity> = app
        .world()
        .get::<Children>(outer)
        .unwrap()
        .iter()
        .filter(|&entity| app.world().get::<Pane>(entity).is_some())
        .collect();
    assert_eq!(restored.len(), 2);
    assert_eq!(app.world().get::<PaneId>(restored[0]).unwrap().0, "pane-a");
    assert!(app.world().get::<PaneSplit>(restored[0]).is_none());
    let surviving_split = restored[1];
    assert_eq!(
        app.world()
            .get::<PaneSplit>(surviving_split)
            .unwrap()
            .direction,
        PaneSplitDirection::Column
    );
    let surviving_children: Vec<Entity> = app
        .world()
        .get::<Children>(surviving_split)
        .unwrap()
        .iter()
        .filter(|&entity| app.world().get::<Pane>(entity).is_some())
        .collect();
    assert_eq!(surviving_children, vec![pane_b, pane_c]);
    assert_eq!(app.drain_opens().len(), 1);
}

#[test]
fn reopen_inserts_directly_into_uncollapsed_three_pane_split() {
    let mut app = Fixture::closing();
    let space = app
        .world_mut()
        .spawn((Space, SpaceId("s1".to_string())))
        .id();
    let tab = app.world_mut().spawn((Tab::default(), ChildOf(space))).id();
    let outer = app
        .world_mut()
        .spawn((
            PaneSplitBundle::from(PaneSplitDirection::Row),
            PaneId("outer".to_string()),
            ChildOf(tab),
        ))
        .id();
    let pane_a = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            PaneId("pane-a".to_string()),
            ChildOf(outer),
        ))
        .id();
    let stack_a = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "https://a.example".to_string(),
                ..Default::default()
            },
            ChildOf(pane_a),
        ))
        .id();
    let pane_b = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            PaneId("pane-b".to_string()),
            ChildOf(outer),
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata {
            url: "https://b.example".to_string(),
            ..Default::default()
        },
        ChildOf(pane_b),
    ));
    let pane_c = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            PaneId("pane-c".to_string()),
            ChildOf(outer),
        ))
        .id();
    app.world_mut().spawn((
        Stack::default(),
        PageMetadata {
            url: "https://c.example".to_string(),
            ..Default::default()
        },
        ChildOf(pane_c),
    ));

    app.world_mut().write_message(CloseStackRequest {
        stack: stack_a,
        reason: CloseStackReason::ByUser,
    });
    app.update();
    app.update();

    assert_eq!(
        app.world().get::<PaneSplit>(outer).unwrap().direction,
        PaneSplitDirection::Row
    );
    let surviving: Vec<Entity> = app
        .world()
        .get::<Children>(outer)
        .unwrap()
        .iter()
        .filter(|&entity| app.world().get::<Pane>(entity).is_some())
        .collect();
    assert_eq!(surviving, vec![pane_b, pane_c]);

    app.dispatch_reopen();

    assert_eq!(
        app.world().get::<PaneSplit>(outer).unwrap().direction,
        PaneSplitDirection::Row
    );
    let restored: Vec<Entity> = app
        .world()
        .get::<Children>(outer)
        .unwrap()
        .iter()
        .filter(|&entity| app.world().get::<Pane>(entity).is_some())
        .collect();
    assert_eq!(restored.len(), 3);
    assert_eq!(app.world().get::<PaneId>(restored[0]).unwrap().0, "pane-a");
    assert_eq!(restored[1], pane_b);
    assert_eq!(restored[2], pane_c);
    assert_eq!(app.drain_opens().len(), 1);
}
