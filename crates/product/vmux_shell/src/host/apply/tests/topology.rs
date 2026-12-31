use super::super::*;
use crate::protocol::{LayoutNode, SplitDirection, Stack as StackDto};
use bevy_ecs::prelude::{ChildOf, Children, Entity};
use vmux_api::layout::NodeId;
use vmux_cef::prelude::HostWindow;

use crate::pane::{PaneBundle, PaneSplitBundle, PaneSplitDirection};
use crate::protocol as proto;
use crate::tab::Tab as LayoutTab;
use vmux_flex::prelude::{Direction, Node};

use bevy_ecs::message::Messages;

use super::harness::{
    ApplyHarness, RebindWindowAfterAccept, ReconciliationFixturePlugin, ReparentAfterAccept,
    UnsavedText,
};

#[test]
fn topology_changed_after_acceptance_refuses_before_any_other_effect() {
    let mut fixture = ApplyHarness::new();
    fixture.app.add_plugins(ReconciliationFixturePlugin);
    let foreign = fixture.app.world_mut().spawn(crate::space::Space).id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.pane)
        .insert(ReparentAfterAccept(foreign));
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].name = "Refused".into();
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).unwrap_err().contains("revision"));
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LayoutTab>(fixture.tab)
            .unwrap()
            .name,
        "Work"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChildOf>(fixture.pane)
            .unwrap()
            .parent(),
        foreign
    );
    assert!(fixture.app.world().get_entity(fixture.stack).is_ok());
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<PageOpenRequest>>()
            .is_empty()
    );
}

#[test]
fn reversing_existing_ancestor_order_detaches_retained_nodes_before_reparenting() {
    let mut fixture = ApplyHarness::new();
    let outer = fixture
        .app
        .world_mut()
        .spawn((
            PaneSplitBundle::from(PaneSplitDirection::Row),
            ChildOf(fixture.tab),
        ))
        .id();
    let inner = fixture
        .app
        .world_mut()
        .spawn((
            PaneSplitBundle::from(PaneSplitDirection::Row),
            ChildOf(outer),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.pane)
        .insert(ChildOf(inner));
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].root = ApplyHarness::split(
        Some(&NodeId(NodeKind::Split, inner.to_bits()).to_string()),
        vec![ApplyHarness::split(
            Some(&NodeId(NodeKind::Split, outer.to_bits()).to_string()),
            vec![ApplyHarness::pane(
                Some(&NodeId(NodeKind::Pane, fixture.pane.to_bits()).to_string()),
                vec![StackDto {
                    id: Some(NodeId(NodeKind::Stack, fixture.stack.to_bits()).to_string()),
                    ..Default::default()
                }],
            )],
            vec![],
        )],
        vec![],
    );
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_ok());
    assert_eq!(
        fixture.app.world().get::<ChildOf>(inner).unwrap().parent(),
        fixture.tab
    );
    assert_eq!(
        fixture.app.world().get::<ChildOf>(outer).unwrap().parent(),
        inner
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChildOf>(fixture.pane)
            .unwrap()
            .parent(),
        outer
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChildOf>(fixture.stack)
            .unwrap()
            .parent(),
        fixture.pane
    );
}

#[test]
fn a_new_pane_receives_its_requested_weight_and_zoom_without_losing_existing_content() {
    let mut fixture = ApplyHarness::new();
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].root = ApplyHarness::split(
        None,
        vec![
            LayoutNode::Pane {
                id: None,
                is_zoomed: true,
                stacks: vec![StackDto {
                    url: "https://example.com".into(),
                    kind: "browser".into(),
                    ..Default::default()
                }],
            },
            ApplyHarness::pane(
                Some(&NodeId(NodeKind::Pane, fixture.pane.to_bits()).to_string()),
                vec![StackDto {
                    id: Some(NodeId(NodeKind::Stack, fixture.stack.to_bits()).to_string()),
                    ..Default::default()
                }],
            ),
        ],
        vec![3.0, 1.0],
    );
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_ok());
    let root = fixture
        .app
        .world()
        .get::<Children>(fixture.tab)
        .unwrap()
        .iter()
        .next()
        .unwrap();
    let children: Vec<Entity> = fixture
        .app
        .world()
        .get::<Children>(root)
        .unwrap()
        .iter()
        .collect();
    assert_eq!(children[1], fixture.pane);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<crate::pane::PaneSize>(children[0])
            .unwrap()
            .flex_grow,
        3.0
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<crate::pane::Zoomed>(fixture.tab)
            .unwrap()
            .leaf,
        children[0]
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChildOf>(fixture.stack)
            .unwrap()
            .parent(),
        fixture.pane
    );
}
#[test]
fn response_reports_requested_tab_order_from_canonical_siblings() {
    let mut fixture = ApplyHarness::new();
    let second = fixture
        .app
        .world_mut()
        .spawn((
            LayoutTab {
                name: "Second".into(),
                startup_dir: None,
            },
            ChildOf(fixture.space),
        ))
        .id();
    let leaf = fixture
        .app
        .world_mut()
        .spawn((PaneBundle::default(), ChildOf(second)))
        .id();
    let mut snapshot = fixture.intent();
    snapshot.tabs.insert(
        0,
        proto::Tab {
            id: Some(NodeId(NodeKind::Tab, second.to_bits()).to_string()),
            name: "Second".into(),
            is_active: false,
            root: ApplyHarness::pane(
                Some(&NodeId(NodeKind::Pane, leaf.to_bits()).to_string()),
                vec![],
            ),
        },
    );
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    let response = fixture.response([1; 16]).unwrap();
    let expected = vec![
        Some(NodeId(NodeKind::Tab, second.to_bits()).to_string()),
        Some(NodeId(NodeKind::Tab, fixture.tab.to_bits()).to_string()),
    ];
    assert_eq!(
        response
            .tabs
            .into_iter()
            .map(|tab| tab.id)
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn an_unsettled_page_without_a_capture_source_refuses_closure() {
    let mut fixture = ApplyHarness::new();
    let surface = fixture
        .app
        .world_mut()
        .spawn((crate::Browser, ChildOf(fixture.stack)))
        .id();
    let buffer = fixture
        .app
        .world_mut()
        .spawn((UnsavedText("unsaved bytes".into()), ChildOf(surface)))
        .id();
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].root = ApplyHarness::pane(
        Some(&NodeId(NodeKind::Pane, fixture.pane.to_bits()).to_string()),
        vec![],
    );
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_err());
    assert_eq!(
        fixture.app.world().get::<UnsavedText>(buffer).unwrap().0,
        "unsaved bytes"
    );
    assert!(fixture.app.world().get_entity(fixture.stack).is_ok());
}
#[test]
fn new_layout_roots_inherit_the_canonical_host_window() {
    let mut fixture = ApplyHarness::new();
    let window = fixture.app.world_mut().spawn_empty().id();
    let host = fixture
        .app
        .world_mut()
        .spawn((HostWindow(window), crate::window::WindowHost(window)))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.space)
        .insert(ChildOf(host));
    let snapshot = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: None,
            name: "New".into(),
            is_active: false,
            root: ApplyHarness::pane(
                None,
                vec![StackDto {
                    url: "https://example.com".into(),
                    kind: "browser".into(),
                    ..Default::default()
                }],
            ),
        }],
        focused: Default::default(),
    };
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_ok());
    let tab = fixture
        .app
        .world()
        .get::<Children>(fixture.space)
        .unwrap()
        .iter()
        .next()
        .unwrap();
    let root = fixture
        .app
        .world()
        .get::<Children>(tab)
        .unwrap()
        .iter()
        .next()
        .unwrap();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_cef::prelude::HostWindow>(root)
            .unwrap()
            .0,
        window
    );
}

#[test]
fn window_binding_changed_after_acceptance_refuses_before_mutation() {
    let mut fixture = ApplyHarness::new();
    fixture.app.add_plugins(ReconciliationFixturePlugin);
    let first = fixture.app.world_mut().spawn_empty().id();
    let second = fixture.app.world_mut().spawn_empty().id();
    let host = fixture
        .app
        .world_mut()
        .spawn((
            HostWindow(first),
            crate::window::WindowHost(first),
            RebindWindowAfterAccept(second),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.space)
        .insert(ChildOf(host));
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].name = "Refused".into();
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).unwrap_err().contains("revision"));
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LayoutTab>(fixture.tab)
            .unwrap()
            .name,
        "Work"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_cef::prelude::HostWindow>(host)
            .unwrap()
            .0,
        second
    );
}
#[test]
fn multiple_active_spaces_use_the_canonical_focused_owner() {
    let mut fixture = ApplyHarness::new();
    let other = fixture
        .app
        .world_mut()
        .spawn((crate::space::Space, vmux_ecs::Active))
        .id();
    let tab = fixture
        .app
        .world_mut()
        .spawn((
            LayoutTab {
                name: "Other".into(),
                startup_dir: None,
            },
            ChildOf(other),
        ))
        .id();
    let leaf = fixture
        .app
        .world_mut()
        .spawn((PaneBundle::default(), ChildOf(tab)))
        .id();
    let profile = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<crate::active_pane::ProfileId>>()
        .single(fixture.app.world())
        .unwrap();
    fixture
        .app
        .world_mut()
        .entity_mut(profile)
        .insert(crate::active_pane::ActiveStack {
            tab: Some(tab),
            pane: Some(leaf),
            stack: None,
        });
    let snapshot = LayoutSnapshot {
        space_id: None,
        tabs: vec![proto::Tab {
            id: Some(NodeId(NodeKind::Tab, tab.to_bits()).to_string()),
            name: "Selected".into(),
            is_active: false,
            root: ApplyHarness::pane(
                Some(&NodeId(NodeKind::Pane, leaf.to_bits()).to_string()),
                vec![],
            ),
        }],
        focused: Default::default(),
    };
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_ok());
    assert_eq!(
        fixture.app.world().get::<LayoutTab>(tab).unwrap().name,
        "Selected"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LayoutTab>(fixture.tab)
            .unwrap()
            .name,
        "Work"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChildOf>(fixture.stack)
            .unwrap()
            .parent(),
        fixture.pane
    );
}
#[test]
fn coupled_split_direction_and_weight_commit_to_the_same_render_node() {
    let mut fixture = ApplyHarness::new();
    let nested = fixture
        .app
        .world_mut()
        .spawn((
            PaneSplitBundle::from(PaneSplitDirection::Row),
            ChildOf(fixture.tab),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.pane)
        .insert(ChildOf(nested));
    let mut snapshot = fixture.intent();
    snapshot.tabs[0].root = ApplyHarness::split(
        None,
        vec![LayoutNode::Split {
            id: Some(NodeId(NodeKind::Split, nested.to_bits()).to_string()),
            direction: SplitDirection::Column,
            flex_weights: vec![1.0],
            children: vec![ApplyHarness::pane(
                Some(&NodeId(NodeKind::Pane, fixture.pane.to_bits()).to_string()),
                vec![StackDto {
                    id: Some(NodeId(NodeKind::Stack, fixture.stack.to_bits()).to_string()),
                    ..Default::default()
                }],
            )],
        }],
        vec![3.0],
    );
    fixture.submit([1; 16], snapshot);
    fixture.app.update();
    assert!(fixture.response([1; 16]).is_ok());
    let render = fixture.app.world().get::<Node>(nested).unwrap();
    assert_eq!(render.flex_direction, Direction::Column);
    assert_eq!(render.flex_grow, 3.0);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ChildOf>(fixture.stack)
            .unwrap()
            .parent(),
        fixture.pane
    );
}
