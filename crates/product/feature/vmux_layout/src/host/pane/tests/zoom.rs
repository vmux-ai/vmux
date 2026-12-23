use super::*;
use crate::host::command::LayoutRequestPlugin;
use crate::tab::Tab;
use bevy::window::PrimaryWindow;
use vmux_api::open_target::{PaneDirection, PaneOpenMode, PaneTarget};
use vmux_command::CommandPlugin;

#[test]
fn zoomed_component_constructs_and_reads_back() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);

    let leaf = app.world_mut().spawn(Pane).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Zoomed {
                leaf,
                hidden: vec![],
            },
        ))
        .id();

    let z = app.world().get::<Zoomed>(tab).expect("Zoomed present");
    assert_eq!(z.leaf, leaf);
    assert!(z.hidden.is_empty());
}

#[test]
fn zoom_command_inserts_zoomed_with_correct_hidden_set() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
    ))
    .add_message::<LauncherDismissRequest>()
    .insert_resource(test_settings())
    .add_plugins(PaneZoomPlugin);

    let _window = app.world_mut().spawn(PrimaryWindow).id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt::now()))
        .id();
    let split = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let leaf_a = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt::now(),
            ChildOf(split),
        ))
        .id();
    let leaf_b = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt::now(),
            ChildOf(split),
        ))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt::now(), ChildOf(leaf_a)));
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt::now(), ChildOf(leaf_b)));
    app.world_mut()
        .entity_mut(leaf_b)
        .insert(LastActivatedAt::now());

    app.world_mut()
        .resource_mut::<Messages<ToggleZoomRequest>>()
        .write(ToggleZoomRequest);

    app.update();

    let z = app
        .world()
        .get::<Zoomed>(tab)
        .expect("Zoomed inserted on tab");
    assert_eq!(z.leaf, leaf_b);
    assert_eq!(z.hidden, vec![leaf_a]);
}

#[test]
fn zoom_command_on_zoomed_tab_removes_zoomed() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
    ))
    .add_message::<LauncherDismissRequest>()
    .insert_resource(test_settings())
    .add_plugins(PaneZoomPlugin);

    let _window = app.world_mut().spawn(PrimaryWindow).id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt::now()))
        .id();
    let split = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let leaf_a = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt::now(),
            ChildOf(split),
        ))
        .id();
    let leaf_b = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt::now(),
            ChildOf(split),
        ))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt::now(), ChildOf(leaf_a)));
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt::now(), ChildOf(leaf_b)));
    app.world_mut()
        .entity_mut(leaf_b)
        .insert(LastActivatedAt::now());

    app.world_mut()
        .resource_mut::<Messages<ToggleZoomRequest>>()
        .write(ToggleZoomRequest);
    app.update();
    assert!(app.world().get::<Zoomed>(tab).is_some());

    app.world_mut()
        .resource_mut::<Messages<ToggleZoomRequest>>()
        .write(ToggleZoomRequest);
    app.update();
    assert!(app.world().get::<Zoomed>(tab).is_none());
}

#[test]
fn zoom_command_on_single_pane_tab_is_noop() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
    ))
    .add_message::<LauncherDismissRequest>()
    .insert_resource(test_settings())
    .add_plugins(PaneZoomPlugin);

    let _window = app.world_mut().spawn(PrimaryWindow).id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt::now()))
        .id();
    let only = app
        .world_mut()
        .spawn((Pane, Node::default(), LastActivatedAt::now(), ChildOf(tab)))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt::now(), ChildOf(only)));

    app.world_mut()
        .resource_mut::<Messages<ToggleZoomRequest>>()
        .write(ToggleZoomRequest);
    app.update();

    assert!(app.world().get::<Zoomed>(tab).is_none());
}

#[test]
fn removing_zoomed_pane_clears_zoom_state() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
        PaneZoomPlugin,
    ));

    let leaf_a = app.world_mut().spawn((Pane, Node::default())).id();
    let leaf_b = app.world_mut().spawn((Pane, Node::default())).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Zoomed {
                leaf: leaf_b,
                hidden: vec![leaf_a],
            },
        ))
        .id();

    app.update();

    app.world_mut().despawn(leaf_b);
    app.update();

    assert!(
        app.world().get::<Zoomed>(tab).is_none(),
        "Zoomed should be cleared when its leaf is despawned"
    );
}

#[test]
fn split_command_auto_unzooms_first() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
    ))
    .add_message::<LauncherDismissRequest>()
    .insert_resource(test_settings())
    .add_plugins(PaneZoomPlugin);

    let _window = app.world_mut().spawn(PrimaryWindow).id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt::now()))
        .id();
    let split = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let leaf_a = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt::now(),
            ChildOf(split),
        ))
        .id();
    let leaf_b = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt::now(),
            ChildOf(split),
        ))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt::now(), ChildOf(leaf_a)));
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt::now(), ChildOf(leaf_b)));
    app.world_mut()
        .entity_mut(leaf_b)
        .insert(LastActivatedAt::now());

    app.world_mut()
        .resource_mut::<Messages<ToggleZoomRequest>>()
        .write(ToggleZoomRequest);
    app.update();
    assert!(app.world().get::<Zoomed>(tab).is_some());

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            direction: PaneDirection::Bottom,
            target: PaneTarget::NewSplit,
            mode: PaneOpenMode::NewStack,
            url: None,
        });
    app.update();

    assert!(
        app.world().get::<Zoomed>(tab).is_none(),
        "open-in-pane should auto-unzoom"
    );
}

#[test]
fn select_command_auto_unzooms() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
    ))
    .add_message::<LauncherDismissRequest>()
    .insert_resource(test_settings())
    .add_plugins(PaneZoomPlugin);

    let _window = app.world_mut().spawn(PrimaryWindow).id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt::now()))
        .id();
    let split = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let leaf_a = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt::now(),
            ChildOf(split),
        ))
        .id();
    let leaf_b = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt::now(),
            ChildOf(split),
        ))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt::now(), ChildOf(leaf_a)));
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt::now(), ChildOf(leaf_b)));
    app.world_mut()
        .entity_mut(leaf_b)
        .insert(LastActivatedAt::now());

    app.world_mut()
        .resource_mut::<Messages<ToggleZoomRequest>>()
        .write(ToggleZoomRequest);
    app.update();
    assert!(app.world().get::<Zoomed>(tab).is_some());

    app.world_mut()
        .resource_mut::<Messages<FocusRequest>>()
        .write(FocusRequest::direction(PaneDirection::Left));
    app.update();

    assert!(
        app.world().get::<Zoomed>(tab).is_none(),
        "navigation should auto-unzoom"
    );
}

#[test]
fn removing_zoomed_restores_display_flex() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
        PaneZoomPlugin,
    ));

    let leaf = app.world_mut().spawn((Pane, Node::default())).id();
    let sib = app
        .world_mut()
        .spawn((
            Pane,
            Node {
                display: Display::None,
                ..default()
            },
        ))
        .id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Zoomed {
                leaf,
                hidden: vec![sib],
            },
        ))
        .id();

    app.update();

    app.world_mut().entity_mut(tab).remove::<Zoomed>();
    app.update();

    assert_eq!(app.world().get::<Node>(sib).unwrap().display, Display::Flex);
    let _ = leaf;
}

#[test]
fn sync_zoom_visibility_sets_display_none_on_hidden_entities() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
        PaneZoomPlugin,
    ));

    let leaf = app.world_mut().spawn((Pane, Node::default())).id();
    let sib_a = app.world_mut().spawn((Pane, Node::default())).id();
    let sib_b = app.world_mut().spawn((Pane, Node::default())).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Zoomed {
                leaf,
                hidden: vec![sib_a, sib_b],
            },
        ))
        .id();

    app.update();

    assert_eq!(
        app.world().get::<Node>(sib_a).unwrap().display,
        Display::None
    );
    assert_eq!(
        app.world().get::<Node>(sib_b).unwrap().display,
        Display::None
    );
    assert_eq!(
        app.world().get::<Node>(leaf).unwrap().display,
        Display::Flex
    );

    let _ = tab;
}

#[test]
fn zoom_hides_siblings_at_each_split_ancestor() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
        PaneZoomPlugin,
    ));

    let _window = app.world_mut().spawn(PrimaryWindow).id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1)))
        .id();
    let split_root = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(tab),
        ))
        .id();
    let left = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt(2),
            ChildOf(split_root),
        ))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(2), ChildOf(left)));
    let right_split = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
            ChildOf(split_root),
        ))
        .id();
    let right_top = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt(4),
            ChildOf(right_split),
        ))
        .id();
    let right_bot = app
        .world_mut()
        .spawn((
            Pane,
            Node::default(),
            LastActivatedAt(3),
            ChildOf(right_split),
        ))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(4), ChildOf(right_top)));
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(3), ChildOf(right_bot)));
    app.world_mut()
        .resource_mut::<Messages<ToggleZoomRequest>>()
        .write(ToggleZoomRequest);

    app.update();

    let zoomed = app.world().get::<Zoomed>(tab).expect("tab is zoomed");
    assert_eq!(zoomed.leaf, right_top);
    assert_eq!(zoomed.hidden.len(), 2);
    assert!(zoomed.hidden.contains(&right_bot));
    assert!(zoomed.hidden.contains(&left));
}

#[test]
fn closing_zoomed_pane_mid_transition_restores_hidden_panes_and_gaps() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
    ))
    .add_message::<LauncherDismissRequest>()
    .insert_resource(test_settings())
    .add_plugins(PaneZoomPlugin);

    let _window = app.world_mut().spawn(PrimaryWindow).id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt::now()))
        .id();
    let split = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            Node {
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(crate::event::PANE_GAP_PX),
                ..default()
            },
            ChildOf(tab),
        ))
        .id();
    let leaf_a = app
        .world_mut()
        .spawn((
            Pane,
            PaneSize { flex_grow: 2.0 },
            Node {
                flex_grow: 2.0,
                ..default()
            },
            LastActivatedAt(10),
            ChildOf(split),
        ))
        .id();
    let leaf_b = app
        .world_mut()
        .spawn((
            Pane,
            PaneSize { flex_grow: 1.0 },
            Node {
                flex_grow: 1.0,
                ..default()
            },
            LastActivatedAt(20),
            ChildOf(split),
        ))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(10), ChildOf(leaf_a)));
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(20), ChildOf(leaf_b)));

    app.world_mut()
        .resource_mut::<Messages<ToggleZoomRequest>>()
        .write(ToggleZoomRequest);
    app.update();
    assert!(app.world().get::<Zoomed>(tab).is_some());

    {
        let mut node_a = app.world_mut().get_mut::<Node>(leaf_a).unwrap();
        node_a.display = Display::None;
        node_a.flex_grow = 0.0;
    }
    app.world_mut().get_mut::<Node>(split).unwrap().column_gap = Val::Px(0.0);

    app.world_mut().despawn(leaf_b);
    app.update();

    assert!(app.world().get::<Zoomed>(tab).is_none());
    let node_a = app.world().get::<Node>(leaf_a).unwrap();
    assert_eq!(node_a.display, Display::Flex);
    assert_eq!(node_a.flex_grow, 2.0);
    assert_eq!(
        app.world().get::<Node>(split).unwrap().column_gap,
        Val::Px(crate::event::PANE_GAP_PX)
    );
}

#[test]
fn non_animated_unzoom_restores_ancestor_split_gaps() {
    let mut app = App::new();
    let mut settings = test_settings();
    settings.pane.gap = 12.0;
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
        PaneZoomPlugin,
    ))
    .insert_resource(settings);

    let tab = app.world_mut().spawn(Tab::default()).id();
    let split = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
            Node {
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(0.0),
                ..default()
            },
            ChildOf(tab),
        ))
        .id();
    let leaf = app
        .world_mut()
        .spawn((Pane, Node::default(), ChildOf(split)))
        .id();
    let sib = app
        .world_mut()
        .spawn((
            Pane,
            Node {
                display: Display::None,
                flex_grow: 0.0,
                ..default()
            },
            ChildOf(split),
        ))
        .id();
    app.world_mut().entity_mut(tab).insert(Zoomed {
        leaf,
        hidden: vec![sib],
    });
    app.update();

    app.world_mut().entity_mut(tab).remove::<Zoomed>();
    app.update();

    assert_eq!(app.world().get::<Node>(sib).unwrap().display, Display::Flex);
    assert_eq!(
        app.world().get::<Node>(split).unwrap().row_gap,
        Val::Px(12.0)
    );
}

#[test]
fn agent_active_stack_does_not_unzoom_or_block_local_zoom_changes() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::agent::AgentRequestDispatchPlugin,
        vmux_feature::RegistryPlugin,
        CommandPlugin,
        LayoutRequestPlugin,
        PaneZoomPlugin,
    ))
    .insert_resource(test_settings());

    let tab = app.world_mut().spawn(Tab::default()).id();
    let leaf = app
        .world_mut()
        .spawn((Pane, Node::default(), ChildOf(tab)))
        .id();
    let other = app
        .world_mut()
        .spawn((Pane, Node::default(), ChildOf(tab)))
        .id();
    app.world_mut().entity_mut(tab).insert(Zoomed {
        leaf,
        hidden: vec![other],
    });
    let agent = app
        .world_mut()
        .spawn((
            crate::active_pane::ProfileId::agent("agent-1"),
            crate::active_pane::ActiveStack {
                tab: Some(tab),
                pane: Some(other),
                stack: None,
            },
        ))
        .id();
    let local = app
        .world_mut()
        .spawn((
            crate::active_pane::ProfileId::local(),
            crate::active_pane::ActiveStack {
                tab: Some(tab),
                pane: Some(leaf),
                stack: None,
            },
        ))
        .id();

    app.update();
    assert!(app.world().get::<Zoomed>(tab).is_some());

    app.world_mut()
        .get_mut::<crate::active_pane::ActiveStack>(agent)
        .unwrap()
        .tab = None;
    app.world_mut()
        .get_mut::<crate::active_pane::ActiveStack>(local)
        .unwrap()
        .pane = Some(other);
    app.update();
    assert!(app.world().get::<Zoomed>(tab).is_none());
}
