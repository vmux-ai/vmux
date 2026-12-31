use std::collections::HashSet;

use super::super::*;
use crate::protocol::{Focus, Stack as StackDto};
use bevy_app::App;
use bevy_ecs::prelude::{ChildOf, Entity};

use crate::pane::{Pane, PaneSize, PaneSplit, PaneSplitDirection};
use crate::protocol as proto;
use crate::stack::Stack;
use crate::tab::Tab as LayoutTab;
use vmux_api::layout::NodeId;
use vmux_ecs::LastActivatedAt;

use super::harness::ApplyHarness;

#[test]
fn apply_closes_are_scoped_to_active_space() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    let space_a = app
        .world_mut()
        .spawn((crate::space::Space, vmux_ecs::Active))
        .id();
    let space_b = app.world_mut().spawn(crate::space::Space).id();
    let tab_a = app
        .world_mut()
        .spawn((crate::tab::Tab::default(), ChildOf(space_a)))
        .id();
    let pane_a = app.world_mut().spawn((Pane, ChildOf(tab_a))).id();
    let tab_b = app
        .world_mut()
        .spawn((crate::tab::Tab::default(), ChildOf(space_b)))
        .id();
    let pane_b = app.world_mut().spawn((Pane, ChildOf(tab_b))).id();
    let snapshot = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab_a.to_bits()).to_string()),
            name: String::new(),
            is_active: true,
            root: proto::LayoutNode::Pane {
                id: Some(NodeId(NodeKind::Pane, pane_a.to_bits()).to_string()),
                is_zoomed: false,
                stacks: vec![],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snapshot).unwrap();

    assert!(app.world().get_entity(tab_b).is_ok());
    assert!(app.world().get_entity(pane_b).is_ok());
}

#[test]
fn validate_accepts_minimal_existing_layout() {
    let snap = ApplyHarness::snapshot(
        ApplyHarness::pane(
            Some("pane:2"),
            vec![StackDto {
                id: Some("stack:3".into()),
                ..Default::default()
            }],
        ),
        Focus {
            tab: Some("tab:1".into()),
            pane: Some("pane:2".into()),
            stack: Some("stack:3".into()),
        },
    );
    assert!(
        super::super::intent::NodeValidator::try_from((
            &mut HashSet::new(),
            &Reconcile {
                request_id: [0; 16],
                snapshot: snap
            }
        ))
        .is_ok()
    );
}

#[test]
fn validate_rejects_duplicate_pane_id() {
    let snap = ApplyHarness::snapshot(
        ApplyHarness::split(
            Some("split:4"),
            vec![
                ApplyHarness::pane(Some("pane:2"), vec![]),
                ApplyHarness::pane(Some("pane:2"), vec![]),
            ],
            vec![1.0, 1.0],
        ),
        Focus::default(),
    );
    assert!(matches!(
        super::super::intent::NodeValidator::try_from((
            &mut HashSet::new(),
            &Reconcile {
                request_id: [0; 16],
                snapshot: snap,
            }
        )),
        Err(error) if error.contains("DuplicateId")
    ));
}

#[test]
fn validate_rejects_new_pane_without_tabs() {
    let snap = ApplyHarness::snapshot(ApplyHarness::pane(None, vec![]), Focus::default());
    assert!(matches!(
        super::super::intent::NodeValidator::try_from((
            &mut HashSet::new(),
            &Reconcile {
                request_id: [0; 16],
                snapshot: snap,
            }
        )),
        Err(error) if error.contains("NewPaneMissingStacks")
    ));
}

#[test]
fn validate_rejects_new_tab_without_url() {
    let snap = ApplyHarness::snapshot(
        ApplyHarness::pane(
            None,
            vec![StackDto {
                id: None,
                url: String::new(),
                kind: "browser".into(),
                ..Default::default()
            }],
        ),
        Focus::default(),
    );
    assert!(matches!(
        super::super::intent::NodeValidator::try_from((
            &mut HashSet::new(),
            &Reconcile {
                request_id: [0; 16],
                snapshot: snap,
            }
        )),
        Err(error) if error.contains("NewStackMissingUrl")
    ));
}

#[test]
fn validate_rejects_new_tab_without_kind() {
    let snap = ApplyHarness::snapshot(
        ApplyHarness::pane(
            None,
            vec![StackDto {
                id: None,
                url: "https://x".into(),
                kind: String::new(),
                ..Default::default()
            }],
        ),
        Focus::default(),
    );
    assert!(matches!(
        super::super::intent::NodeValidator::try_from((
            &mut HashSet::new(),
            &Reconcile {
                request_id: [0; 16],
                snapshot: snap,
            }
        )),
        Err(error) if error.contains("NewStackMissingKind")
    ));
}

#[test]
fn validate_rejects_focus_to_unknown_id() {
    let snap = ApplyHarness::snapshot(
        ApplyHarness::pane(
            Some("pane:2"),
            vec![StackDto {
                id: Some("stack:3".into()),
                ..Default::default()
            }],
        ),
        Focus {
            tab: Some("tab:1".into()),
            pane: Some("pane:99".into()),
            stack: None,
        },
    );
    assert!(matches!(
        super::super::intent::NodeValidator::try_from((
            &mut HashSet::new(),
            &Reconcile {
                request_id: [0; 16],
                snapshot: snap,
            }
        )),
        Err(error) if error.contains("FocusReferencesUnknownId")
    ));
}

#[test]
fn validate_rejects_wrong_kind_in_position() {
    let snap = ApplyHarness::snapshot(
        ApplyHarness::pane(Some("stack:2"), vec![]),
        Focus::default(),
    );
    assert!(matches!(
        super::super::intent::NodeValidator::try_from((
            &mut HashSet::new(),
            &Reconcile {
                request_id: [0; 16],
                snapshot: snap,
            }
        )),
        Err(error) if error.contains("WrongKindForPosition")
    ));
}

#[test]
fn validate_rejects_flex_weights_length_mismatch() {
    let snap = ApplyHarness::snapshot(
        ApplyHarness::split(
            Some("split:4"),
            vec![ApplyHarness::pane(
                Some("pane:2"),
                vec![StackDto {
                    id: Some("stack:3".into()),
                    ..Default::default()
                }],
            )],
            vec![1.0, 2.0],
        ),
        Focus::default(),
    );
    assert!(matches!(
        super::super::intent::NodeValidator::try_from((
            &mut HashSet::new(),
            &Reconcile {
                request_id: [0; 16],
                snapshot: snap,
            }
        )),
        Err(error) if error.contains("FlexWeightsLengthMismatch")
    ));
}

#[test]
fn updating_split_direction_changes_component() {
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
    let _pane_a = app.world_mut().spawn((Pane, ChildOf(split_e))).id();
    let _pane_b = app.world_mut().spawn((Pane, ChildOf(split_e))).id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Split {
                id: Some(NodeId(NodeKind::Split, split_e.to_bits()).to_string()),
                direction: proto::SplitDirection::Column,
                flex_weights: vec![],
                children: vec![],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snap).unwrap();
    let updated = app.world().get::<PaneSplit>(split_e).unwrap();
    assert_eq!(updated.direction, PaneSplitDirection::Column);
}

#[test]
fn updating_flex_weights_writes_pane_size_flex_grow() {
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
    let pane_a = app
        .world_mut()
        .spawn((Pane, PaneSize { flex_grow: 1.0 }, ChildOf(split_e)))
        .id();
    let pane_b = app
        .world_mut()
        .spawn((Pane, PaneSize { flex_grow: 1.0 }, ChildOf(split_e)))
        .id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Split {
                id: Some(NodeId(NodeKind::Split, split_e.to_bits()).to_string()),
                direction: proto::SplitDirection::Row,
                flex_weights: vec![3.0, 1.0],
                children: vec![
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
    assert_eq!(app.world().get::<PaneSize>(pane_a).unwrap().flex_grow, 3.0);
    assert_eq!(app.world().get::<PaneSize>(pane_b).unwrap().flex_grow, 1.0);
}

#[test]
fn moves_pane_to_new_parent() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    let tab = app
        .world_mut()
        .spawn(LayoutTab {
            name: "S".into(),
            startup_dir: None,
        })
        .id();
    let split_a = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let split_b = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let moved = app.world_mut().spawn((Pane, ChildOf(split_a))).id();
    let _filler_b = app.world_mut().spawn((Pane, ChildOf(split_b))).id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "S".into(),
            is_active: true,
            root: proto::LayoutNode::Split {
                id: Some(NodeId(NodeKind::Split, split_a.to_bits()).to_string()),
                direction: proto::SplitDirection::Row,
                flex_weights: vec![],
                children: vec![proto::LayoutNode::Split {
                    id: Some(NodeId(NodeKind::Split, split_b.to_bits()).to_string()),
                    direction: proto::SplitDirection::Row,
                    flex_weights: vec![],
                    children: vec![proto::LayoutNode::Pane {
                        id: Some(NodeId(NodeKind::Pane, moved.to_bits()).to_string()),
                        is_zoomed: false,
                        stacks: vec![],
                    }],
                }],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snap).unwrap();
    let parent = app.world().get::<ChildOf>(moved).map(|p| p.parent());
    assert_eq!(parent, Some(split_b));
}

#[test]
fn moves_stack_to_new_tab_reparents_it() {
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
    let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(pane)))
        .id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![
            proto::Tab {
                id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
                name: "S".into(),
                is_active: false,
                root: proto::LayoutNode::Pane {
                    id: Some(NodeId(NodeKind::Pane, pane.to_bits()).to_string()),
                    is_zoomed: false,
                    stacks: vec![],
                },
            },
            proto::Tab {
                id: None,
                name: "YouTube".into(),
                is_active: true,
                root: proto::LayoutNode::Pane {
                    id: None,
                    is_zoomed: false,
                    stacks: vec![proto::Stack {
                        id: Some(NodeId(NodeKind::Stack, stack.to_bits()).to_string()),
                        ..Default::default()
                    }],
                },
            },
        ],
        focused: proto::Focus::default(),
    };
    ApplyHarness::apply(&mut app, snap).unwrap();

    let s_parent = app
        .world()
        .get::<ChildOf>(stack)
        .map(|p| p.parent())
        .expect("moved stack still has a parent");
    assert_ne!(
        s_parent, pane,
        "stack should be reparented out of the original pane"
    );
    let s_grandparent = app.world().get::<ChildOf>(s_parent).map(|p| p.parent());
    assert!(
        s_grandparent.is_some() && s_grandparent != Some(tab),
        "moved stack's pane should live under the new tab, not the original"
    );
}

#[test]
fn snapshot_active_tab_becomes_most_recently_activated() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<crate::TerminalLayoutSpawnRequest>()
        .add_message::<PageOpenRequest>();
    let active_tab = app
        .world_mut()
        .spawn((
            LayoutTab {
                name: "A".into(),
                startup_dir: None,
            },
            LastActivatedAt(1),
        ))
        .id();
    let active_pane = app.world_mut().spawn((Pane, ChildOf(active_tab))).id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![
            proto::Tab {
                id: Some(NodeId(NodeKind::Tab, active_tab.to_bits()).to_string()),
                name: "A".into(),
                is_active: true,
                root: proto::LayoutNode::Pane {
                    id: Some(NodeId(NodeKind::Pane, active_pane.to_bits()).to_string()),
                    is_zoomed: false,
                    stacks: vec![],
                },
            },
            proto::Tab {
                id: None,
                name: "New".into(),
                is_active: false,
                root: proto::LayoutNode::Pane {
                    id: None,
                    is_zoomed: false,
                    stacks: vec![proto::Stack {
                        id: None,
                        url: "https://example.com".into(),
                        kind: "browser".into(),
                        ..Default::default()
                    }],
                },
            },
        ],
        focused: proto::Focus::default(),
    };
    ApplyHarness::apply(&mut app, snap).unwrap();

    let mut q = app
        .world_mut()
        .query_filtered::<(Entity, &LastActivatedAt), With<LayoutTab>>();
    let ts: Vec<(Entity, i64)> = q.iter(app.world()).map(|(e, l)| (e, l.0)).collect();
    let active_ts = ts
        .iter()
        .find(|(e, _)| *e == active_tab)
        .map(|(_, t)| *t)
        .expect("active tab has a timestamp");
    let max_other = ts
        .iter()
        .filter(|(e, _)| *e != active_tab)
        .map(|(_, t)| *t)
        .max()
        .expect("a new tab exists");
    assert!(
        active_ts > max_other,
        "is_active tab ({active_ts}) must out-rank other tabs ({max_other})"
    );
}

#[test]
fn new_tab_parented_as_sibling_of_existing() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<crate::TerminalLayoutSpawnRequest>()
        .add_message::<PageOpenRequest>();
    let main = app.world_mut().spawn_empty().id();
    let tab = app
        .world_mut()
        .spawn((
            LayoutTab {
                name: "A".into(),
                startup_dir: None,
            },
            ChildOf(main),
        ))
        .id();
    let pane = app.world_mut().spawn((Pane, ChildOf(tab))).id();

    let snap = LayoutSnapshot {
        space_id: None,
        tabs: vec![
            proto::Tab {
                id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
                name: "A".into(),
                is_active: true,
                root: proto::LayoutNode::Pane {
                    id: Some(NodeId(NodeKind::Pane, pane.to_bits()).to_string()),
                    is_zoomed: false,
                    stacks: vec![],
                },
            },
            proto::Tab {
                id: None,
                name: "New".into(),
                is_active: false,
                root: proto::LayoutNode::Pane {
                    id: None,
                    is_zoomed: false,
                    stacks: vec![proto::Stack {
                        id: None,
                        url: "https://example.com".into(),
                        kind: "browser".into(),
                        ..Default::default()
                    }],
                },
            },
        ],
        focused: proto::Focus::default(),
    };
    ApplyHarness::apply(&mut app, snap).unwrap();

    let mut q = app
        .world_mut()
        .query_filtered::<(Entity, Option<&ChildOf>), With<LayoutTab>>();
    let parent = q
        .iter(app.world())
        .find(|(e, _)| *e != tab)
        .and_then(|(_, c)| c.map(|c| c.parent()))
        .expect("new tab exists with a parent");
    assert_eq!(
        parent, main,
        "new tab should be a sibling of the existing tab (same parent)"
    );
}

#[test]
fn omitting_pane_from_snapshot_closes_it() {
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
    let keep = app.world_mut().spawn((Pane, ChildOf(split_e))).id();
    let drop_me = app.world_mut().spawn((Pane, ChildOf(split_e))).id();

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
                children: vec![proto::LayoutNode::Pane {
                    id: Some(NodeId(NodeKind::Pane, keep.to_bits()).to_string()),
                    is_zoomed: false,
                    stacks: vec![],
                }],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snap).unwrap();
    assert!(
        app.world().get_entity(drop_me).is_err(),
        "drop_me should be despawned"
    );
    assert!(app.world().get_entity(keep).is_ok(), "keep should survive");
}

#[test]
fn apply_returns_error_for_stale_tab_id_does_not_panic() {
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
    let dead_stack = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(pane_e)))
        .id();
    app.world_mut().entity_mut(dead_stack).despawn();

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
                    id: Some(NodeId(NodeKind::Stack, dead_stack.to_bits()).to_string()),
                    ..Default::default()
                }],
            },
        }],
        focused: proto::Focus::default(),
    };

    let result = ApplyHarness::apply(&mut app, snap);
    assert!(matches!(result, Err(error) if error.contains("MissingReferencedEntity")));
}

#[test]
fn submitting_new_tab_id_none_spawns_stack_entity() {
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
            root: proto::LayoutNode::Pane {
                id: Some(NodeId(NodeKind::Pane, pane_e.to_bits()).to_string()),
                is_zoomed: false,
                stacks: vec![proto::Stack {
                    id: None,
                    url: "https://example.com".into(),
                    kind: "browser".into(),
                    ..Default::default()
                }],
            },
        }],
        focused: proto::Focus::default(),
    };

    ApplyHarness::apply(&mut app, snap).unwrap();

    let stack_count = app
        .world_mut()
        .query_filtered::<Entity, With<Stack>>()
        .iter(app.world())
        .count();
    assert_eq!(stack_count, 1, "one new Stack entity should be spawned");
}
