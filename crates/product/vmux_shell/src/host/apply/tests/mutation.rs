use super::super::*;
use crate::protocol::Tab as TabDto;
use bevy_app::App;
use bevy_ecs::prelude::{ChildOf, Children, Entity};

use crate::pane::{Pane, PaneBundle, PaneSplit, PaneSplitDirection};
use crate::protocol as proto;
use crate::stack::{Stack, StackBundle};
use crate::tab::Tab as LayoutTab;
use vmux_api::layout::NodeId;
use vmux_ecs::LastActivatedAt;
use vmux_flex::prelude::{Direction, Node};

use bevy_ecs::message::Messages;

use super::harness::ApplyHarness;

#[test]
fn malformed_pane_id_skips_subtree_no_orphan_spawn() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<crate::TerminalLayoutSpawnRequest>()
        .add_message::<PageOpenRequest>();

    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();

    let pane_count_before = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, Without<PaneSplit>)>()
        .iter(app.world())
        .count();

    let bad_node = proto::LayoutNode::Pane {
        id: Some("pane:not_a_number".into()),
        is_zoomed: false,
        stacks: vec![proto::Stack {
            id: None,
            url: "https://example.com".into(),
            kind: "browser".into(),
            ..Default::default()
        }],
    };
    let _ = ApplyHarness::apply(
        &mut app,
        LayoutSnapshot {
            space_id: None,
            tabs: vec![TabDto {
                id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
                name: "S".into(),
                is_active: true,
                root: bad_node,
            }],
            focused: Default::default(),
        },
    );

    let pane_count_after = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, Without<PaneSplit>)>()
        .iter(app.world())
        .count();
    assert_eq!(
        pane_count_before, pane_count_after,
        "malformed id must not spawn orphan pane"
    );

    let stack_count = app
        .world_mut()
        .query_filtered::<Entity, With<Stack>>()
        .iter(app.world())
        .count();
    assert_eq!(stack_count, 0, "stacks under malformed pane must not spawn");
}

#[test]
fn malformed_split_id_skips_subtree_no_orphan_spawn() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<crate::TerminalLayoutSpawnRequest>()
        .add_message::<PageOpenRequest>();

    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();

    let split_count_before = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, With<PaneSplit>)>()
        .iter(app.world())
        .count();

    let bad_node = proto::LayoutNode::Split {
        id: Some("split:garbage".into()),
        direction: proto::SplitDirection::Row,
        flex_weights: vec![],
        children: vec![proto::LayoutNode::Pane {
            id: None,
            is_zoomed: false,
            stacks: vec![],
        }],
    };
    let _ = ApplyHarness::apply(
        &mut app,
        LayoutSnapshot {
            space_id: None,
            tabs: vec![TabDto {
                id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
                name: "S".into(),
                is_active: true,
                root: bad_node,
            }],
            focused: Default::default(),
        },
    );

    let split_count_after = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, With<PaneSplit>)>()
        .iter(app.world())
        .count();
    assert_eq!(
        split_count_before, split_count_after,
        "malformed id must not spawn orphan split"
    );

    let pane_count = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, Without<PaneSplit>)>()
        .iter(app.world())
        .count();
    assert_eq!(
        pane_count, 0,
        "children under malformed split must not spawn"
    );
}

#[test]
fn reordering_split_children_swaps_panes() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();
    let split_e = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let pane_a = app.world_mut().spawn((Pane, ChildOf(split_e))).id();
    let pane_b = app.world_mut().spawn((Pane, ChildOf(split_e))).id();
    let pane_c = app.world_mut().spawn((Pane, ChildOf(split_e))).id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Split {
                id: Some(NodeId(NodeKind::Split, split_e.to_bits()).to_string()),
                direction: proto::SplitDirection::Row,
                flex_weights: vec![],
                children: vec![
                    proto::LayoutNode::Pane {
                        id: Some(NodeId(NodeKind::Pane, pane_c.to_bits()).to_string()),
                        is_zoomed: false,
                        stacks: vec![],
                    },
                    proto::LayoutNode::Pane {
                        id: Some(NodeId(NodeKind::Pane, pane_a.to_bits()).to_string()),
                        is_zoomed: false,
                        stacks: vec![],
                    },
                    proto::LayoutNode::Pane {
                        id: Some(NodeId(NodeKind::Pane, pane_b.to_bits()).to_string()),
                        is_zoomed: false,
                        stacks: vec![],
                    },
                ],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snap).unwrap();

    let children = app
        .world()
        .get::<Children>(split_e)
        .expect("split has Children");
    let order: Vec<Entity> = children.iter().collect();
    assert_eq!(
        order,
        vec![pane_c, pane_a, pane_b],
        "Children should match submitted order"
    );
}

#[test]
fn focus_change_updates_the_canonical_selection_path() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));

    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();
    let pane_e = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(pane_e)))
        .id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Pane {
                id: Some(NodeId(NodeKind::Pane, pane_e.to_bits()).to_string()),
                is_zoomed: false,
                stacks: vec![proto::Stack {
                    id: Some(NodeId(NodeKind::Stack, stack.to_bits()).to_string()),
                    ..Default::default()
                }],
            },
        }],
        focused: proto::Focus {
            tab: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            pane: Some(NodeId(NodeKind::Pane, pane_e.to_bits()).to_string()),
            stack: Some(NodeId(NodeKind::Stack, stack.to_bits()).to_string()),
        },
    };

    ApplyHarness::apply(&mut app, snap).unwrap();
    let tab_time = app.world().get::<LastActivatedAt>(tab).unwrap();
    let pane_time = app.world().get::<LastActivatedAt>(pane_e).unwrap();
    let stack_time = app.world().get::<LastActivatedAt>(stack).unwrap();
    assert_eq!(tab_time.0, pane_time.0);
    assert_eq!(pane_time.0, stack_time.0);
}

#[test]
fn apply_response_reports_the_canonical_focus_after_reduction() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    ApplyHarness::install(&mut app);
    app.add_message::<crate::tab::CloseTabRequest>()
        .add_plugins((crate::space::SpaceLayoutPlugin, crate::stack::StackPlugin));
    let space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::CurrentSpace,
            vmux_ecs::Active,
        ))
        .id();
    let first_tab = app
        .world_mut()
        .spawn((
            LayoutTab::default(),
            LastActivatedAt(2),
            vmux_ecs::Active,
            ChildOf(space),
        ))
        .id();
    let first_pane = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            LastActivatedAt(2),
            ChildOf(first_tab),
        ))
        .id();
    let first_stack = app
        .world_mut()
        .spawn((
            StackBundle::default(),
            LastActivatedAt(2),
            vmux_ecs::Active,
            ChildOf(first_pane),
        ))
        .id();
    let second_tab = app
        .world_mut()
        .spawn((LayoutTab::default(), LastActivatedAt(1), ChildOf(space)))
        .id();
    let second_pane = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            LastActivatedAt(1),
            ChildOf(second_tab),
        ))
        .id();
    let second_stack = app
        .world_mut()
        .spawn((
            StackBundle::default(),
            LastActivatedAt(1),
            ChildOf(second_pane),
        ))
        .id();
    let first = proto::Tab {
        id: Some(NodeId(NodeKind::Tab, first_tab.to_bits()).to_string()),
        name: String::new(),
        is_active: false,
        root: proto::LayoutNode::Pane {
            id: Some(NodeId(NodeKind::Pane, first_pane.to_bits()).to_string()),
            is_zoomed: false,
            stacks: vec![proto::Stack {
                id: Some(NodeId(NodeKind::Stack, first_stack.to_bits()).to_string()),
                ..Default::default()
            }],
        },
    };
    let second = proto::Tab {
        id: Some(NodeId(NodeKind::Tab, second_tab.to_bits()).to_string()),
        name: String::new(),
        is_active: true,
        root: proto::LayoutNode::Pane {
            id: Some(NodeId(NodeKind::Pane, second_pane.to_bits()).to_string()),
            is_zoomed: false,
            stacks: vec![proto::Stack {
                id: Some(NodeId(NodeKind::Stack, second_stack.to_bits()).to_string()),
                ..Default::default()
            }],
        },
    };
    let requested = proto::Focus {
        tab: Some(NodeId(NodeKind::Tab, second_tab.to_bits()).to_string()),
        pane: Some(NodeId(NodeKind::Pane, second_pane.to_bits()).to_string()),
        stack: Some(NodeId(NodeKind::Stack, second_stack.to_bits()).to_string()),
    };
    let response = ApplyHarness::apply(
        &mut app,
        LayoutSnapshot {
            space_id: None,
            tabs: vec![first, second],
            focused: requested.clone(),
        },
    )
    .unwrap();

    assert_eq!(response.focused, requested);
    let focused = app
        .world_mut()
        .query_filtered::<&crate::active_pane::ActiveStack, With<crate::active_pane::ProfileId>>()
        .single(app.world())
        .unwrap();
    assert_eq!(focused.stack, Some(second_stack));
}

#[test]
fn apply_focus_preserves_existing_when_dto_fields_omitted() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    ApplyHarness::install(&mut app);

    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();
    let pane_e = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(pane_e)))
        .id();

    {
        let world = app.world_mut();
        let mut query = world.query_filtered::<
            &mut crate::active_pane::ActiveStack,
            With<crate::active_pane::ProfileId>,
        >();
        let mut active = query.single_mut(world).unwrap();
        active.tab = Some(tab);
        active.pane = Some(pane_e);
        active.stack = Some(stack);
    }

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Pane {
                id: Some(NodeId(NodeKind::Pane, pane_e.to_bits()).to_string()),
                is_zoomed: false,
                stacks: vec![proto::Stack {
                    id: Some(NodeId(NodeKind::Stack, stack.to_bits()).to_string()),
                    ..Default::default()
                }],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snap).unwrap();
    let f = {
        let world = app.world_mut();
        let mut query = world.query_filtered::<
            &crate::active_pane::ActiveStack,
            With<crate::active_pane::ProfileId>,
        >();
        *query.single(world).unwrap()
    };
    assert_eq!(f.tab, Some(tab), "focused.tab must be preserved");
    assert_eq!(f.pane, Some(pane_e), "focused.pane must be preserved");
    assert_eq!(f.stack, Some(stack), "focused.stack must be preserved");
}

#[test]
fn new_split_inserts_node_with_flex_direction() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<crate::TerminalLayoutSpawnRequest>()
        .add_message::<PageOpenRequest>();
    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();
    let pane_e = app.world_mut().spawn((Pane, ChildOf(tab))).id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Split {
                id: None,
                direction: proto::SplitDirection::Row,
                flex_weights: vec![],
                children: vec![
                    proto::LayoutNode::Pane {
                        id: Some(NodeId(NodeKind::Pane, pane_e.to_bits()).to_string()),
                        is_zoomed: false,
                        stacks: vec![],
                    },
                    proto::LayoutNode::Pane {
                        id: None,
                        is_zoomed: false,
                        stacks: vec![proto::Stack {
                            id: None,
                            url: "https://example.com".into(),
                            kind: "browser".into(),
                            ..Default::default()
                        }],
                    },
                ],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snap).unwrap();

    let split_count = app
        .world_mut()
        .query_filtered::<&Node, (With<Pane>, With<PaneSplit>)>()
        .iter(app.world())
        .filter(|node| node.flex_direction == Direction::Row)
        .count();
    assert!(
        split_count >= 1,
        "spawn_split should produce a Pane+PaneSplit with Node{{flex_direction: Row}}"
    );
}

#[test]
fn new_split_wraps_existing_pane_without_converting_it() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<crate::TerminalLayoutSpawnRequest>()
        .add_message::<PageOpenRequest>();

    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();
    let existing_pane = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(existing_pane)))
        .id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Split {
                id: None,
                direction: proto::SplitDirection::Row,
                flex_weights: vec![],
                children: vec![
                    proto::LayoutNode::Pane {
                        id: Some(NodeId(NodeKind::Pane, existing_pane.to_bits()).to_string()),
                        is_zoomed: false,
                        stacks: vec![proto::Stack {
                            id: Some(NodeId(NodeKind::Stack, stack.to_bits()).to_string()),
                            ..Default::default()
                        }],
                    },
                    proto::LayoutNode::Pane {
                        id: None,
                        is_zoomed: false,
                        stacks: vec![proto::Stack {
                            id: None,
                            url: "https://example.com".into(),
                            kind: "browser".into(),
                            ..Default::default()
                        }],
                    },
                ],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snap).unwrap();

    assert!(
        app.world().get::<PaneSplit>(existing_pane).is_none(),
        "existing pane should stay a leaf"
    );

    let splits: Vec<Entity> = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, With<PaneSplit>)>()
        .iter(app.world())
        .collect();
    assert_eq!(splits.len(), 1, "exactly one new split entity should exist");
    let new_split = splits[0];

    let node = app.world().get::<Node>(new_split).unwrap();
    assert_eq!(node.flex_direction, Direction::Row);

    let children: Vec<Entity> = app
        .world()
        .get::<Children>(new_split)
        .expect("split has children")
        .iter()
        .collect();
    assert_eq!(children.len(), 2, "split should have two leaf children");
    assert_eq!(
        children[0], existing_pane,
        "existing pane should be first per submitted order"
    );

    let stack_parent = app.world().get::<ChildOf>(stack).map(|p| p.parent());
    assert_eq!(
        stack_parent,
        Some(existing_pane),
        "existing stack should stay under existing pane"
    );
}

#[test]
fn new_root_split_id_none_reuses_existing_root_split_of_tab() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<crate::TerminalLayoutSpawnRequest>()
        .add_message::<PageOpenRequest>();

    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();
    let existing_root = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let existing_leaf = app
        .world_mut()
        .spawn((PaneBundle::default(), ChildOf(existing_root)))
        .id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(existing_leaf)))
        .id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Split {
                id: None,
                direction: proto::SplitDirection::Row,
                flex_weights: vec![],
                children: vec![
                    proto::LayoutNode::Pane {
                        id: Some(NodeId(NodeKind::Pane, existing_leaf.to_bits()).to_string()),
                        is_zoomed: false,
                        stacks: vec![proto::Stack {
                            id: Some(NodeId(NodeKind::Stack, stack.to_bits()).to_string()),
                            ..Default::default()
                        }],
                    },
                    proto::LayoutNode::Pane {
                        id: None,
                        is_zoomed: false,
                        stacks: vec![proto::Stack {
                            id: None,
                            url: "https://example.com".into(),
                            kind: "browser".into(),
                            ..Default::default()
                        }],
                    },
                ],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snap).unwrap();

    let splits: Vec<Entity> = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, With<PaneSplit>)>()
        .iter(app.world())
        .collect();
    assert_eq!(
        splits,
        vec![existing_root],
        "should reuse existing root split, not spawn a new one"
    );

    let children: Vec<Entity> = app
        .world()
        .get::<Children>(existing_root)
        .expect("root split has children")
        .iter()
        .collect();
    assert_eq!(children.len(), 2);
    assert_eq!(children[0], existing_leaf);
}

#[test]
fn serve_snapshot_requests_emits_response() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    ApplyHarness::install(&mut app);

    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();
    let _ = app
        .world_mut()
        .spawn((PaneBundle::default(), ChildOf(tab)))
        .id();

    app.world_mut()
        .resource_mut::<Messages<LayoutSnapshotRequest>>()
        .write(LayoutSnapshotRequest {
            request_id: [7; 16],
            anchor: None,
            space_id: None,
            target: None,
        });
    app.update();

    let responses = app.world().resource::<Messages<LayoutSnapshotResponse>>();
    let mut cursor = responses.get_cursor();
    let response = cursor
        .read(responses)
        .next()
        .expect("expected one response");
    assert_eq!(response.request_id, [7; 16]);
    assert_eq!(response.result.as_ref().unwrap().tabs.len(), 1);
}

#[test]
fn apply_layout_requests_emits_response_with_snapshot() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));

    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();
    let pane = app
        .world_mut()
        .spawn((PaneBundle::default(), ChildOf(tab)))
        .id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Pane {
                id: Some(NodeId(NodeKind::Pane, pane.to_bits()).to_string()),
                is_zoomed: false,
                stacks: vec![],
            },
        }],
        focused: proto::Focus::default(),
    };

    let response = ApplyHarness::apply(&mut app, snap).unwrap();
    assert_eq!(response.tabs.len(), 1);
}

#[test]
fn new_split_preserves_submitted_children_order_with_new_pane_first() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<crate::TerminalLayoutSpawnRequest>()
        .add_message::<PageOpenRequest>();

    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();
    let existing_pane = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(existing_pane)))
        .id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Split {
                id: None,
                direction: proto::SplitDirection::Row,
                flex_weights: vec![],
                children: vec![
                    proto::LayoutNode::Pane {
                        id: None,
                        is_zoomed: false,
                        stacks: vec![proto::Stack {
                            id: None,
                            url: "https://example.com".into(),
                            kind: "browser".into(),
                            ..Default::default()
                        }],
                    },
                    proto::LayoutNode::Pane {
                        id: Some(NodeId(NodeKind::Pane, existing_pane.to_bits()).to_string()),
                        is_zoomed: false,
                        stacks: vec![proto::Stack {
                            id: Some(NodeId(NodeKind::Stack, stack.to_bits()).to_string()),
                            ..Default::default()
                        }],
                    },
                ],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snap).unwrap();

    let splits: Vec<Entity> = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, With<PaneSplit>)>()
        .iter(app.world())
        .collect();
    let new_split = splits[0];
    let children: Vec<Entity> = app
        .world()
        .get::<Children>(new_split)
        .expect("split has children")
        .iter()
        .collect();
    assert_eq!(children.len(), 2);
    assert_eq!(
        children[1], existing_pane,
        "existing pane should be second per submitted order"
    );
}
