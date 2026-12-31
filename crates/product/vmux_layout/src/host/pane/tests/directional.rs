use super::super::open::DirectionalOpenPlugin;
use super::*;
use crate::host::command::LayoutRequestPlugin;
use crate::tab::Tab;
use bevy_ecs::relationship::Relationship;
use bevy_window::PrimaryWindow;
use vmux_api::open_target::{PaneDirection, PaneOpenMode, PaneTarget};
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_ecs::time as ecs_time;
use vmux_manifest::command::CommandRuntimePlugin;

#[derive(Resource, Default)]
struct InPaneCollectedSpawns(Vec<PageOpenRequest>);

fn collect_in_spawns(
    mut reader: MessageReader<PageOpenRequest>,
    mut collected: ResMut<InPaneCollectedSpawns>,
) {
    for req in reader.read() {
        collected.0.push(req.clone());
    }
}

fn build_in_pane_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ecs_time::TimePlugin,
        vmux_ecs::TimestampPlugin,
        vmux_ecs::UiIpcPlugin,
        AgentRequestDispatchPlugin,
        vmux_manifest::RegistryPlugin,
        CommandRuntimePlugin,
        LayoutRequestPlugin,
    ))
    .add_message::<crate::TerminalLayoutSpawnRequest>()
    .add_message::<PageOpenRequest>()
    .add_message::<LauncherDismissRequest>()
    .init_resource::<InPaneCollectedSpawns>()
    .add_plugins(DirectionalOpenPlugin)
    .add_systems(PostUpdate, collect_in_spawns);
    app.world_mut().spawn(test_settings());
    let _window = app.world_mut().spawn(PrimaryWindow).id();
    app
}

fn build_single_pane(app: &mut App) -> (Entity, Entity, Entity) {
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(pane),
        ))
        .id();
    (tab, pane, stack)
}

fn build_pre_split(app: &mut App) -> (Entity, Entity, Entity, Entity) {
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1)))
        .id();
    let split = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            PaneSize::default(),
            Node {
                flex_grow: 1.0,
                flex_direction: Direction::Row,
                ..Default::default()
            },
            ChildOf(tab),
        ))
        .id();
    let left = app
        .world_mut()
        .spawn((PaneBundle::default(), LastActivatedAt(10), ChildOf(split)))
        .id();
    let right = app
        .world_mut()
        .spawn((PaneBundle::default(), LastActivatedAt(5), ChildOf(split)))
        .id();
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(10), ChildOf(left)));
    app.world_mut()
        .spawn((Stack::default(), LastActivatedAt(5), ChildOf(right)));
    (tab, split, left, right)
}

#[test]
fn in_pane_new_split_right_creates_pane_to_the_right() {
    let mut app = build_in_pane_app();
    let (_tab, pane, _stack) = build_single_pane(&mut app);

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            direction: PaneDirection::Right,
            target: PaneTarget::NewSplit,
            mode: PaneOpenMode::NewStack,
            url: Some("https://x".into()),
        });
    app.update();

    assert!(
        app.world().get::<PaneSplit>(pane).is_some(),
        "original pane should now be a split"
    );
    let ps = app.world().get::<PaneSplit>(pane).unwrap();
    assert_eq!(ps.direction, PaneSplitDirection::Row);

    let children: Vec<Entity> = app
        .world()
        .get::<Children>(pane)
        .unwrap()
        .iter()
        .filter(|e| app.world().get::<Pane>(*e).is_some())
        .collect();
    assert_eq!(children.len(), 2, "should have two child panes");

    let collected = app.world().resource::<InPaneCollectedSpawns>();
    assert_eq!(collected.0.len(), 1);
    match &collected.0[0] {
        PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url,
            ..
        } => {
            assert_eq!(url, "https://x");
            let stack_parent = app.world().get::<ChildOf>(*stack).map(|c| c.get()).unwrap();
            assert_eq!(
                stack_parent, children[1],
                "new stack should be in the second (right) pane"
            );
        }
        other => panic!("expected PageOpenRequest, got {other:?}"),
    }
}

#[test]
fn in_pane_new_split_warps_cursor_to_new_pane() {
    let mut app = build_in_pane_app();
    let (_tab, pane, _stack) = build_single_pane(&mut app);

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            direction: PaneDirection::Right,
            target: PaneTarget::NewSplit,
            mode: PaneOpenMode::NewStack,
            url: Some("https://x".into()),
        });
    app.update();

    let children: Vec<Entity> = app
        .world()
        .get::<Children>(pane)
        .unwrap()
        .iter()
        .filter(|e| app.world().get::<Pane>(*e).is_some())
        .collect();

    assert!(app.world().get::<PendingCursorWarp>(children[1]).is_some());
}

#[test]
fn in_pane_new_split_without_url_opens_the_start_page() {
    let mut app = build_in_pane_app();
    let space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            vmux_ecs::Active,
            vmux_contract::EffectiveStartupUrl("vmux://start/".to_string()),
        ))
        .id();
    let (tab, pane, _stack) = build_single_pane(&mut app);
    app.world_mut().entity_mut(tab).insert(ChildOf(space));

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            direction: PaneDirection::Right,
            target: PaneTarget::NewSplit,
            mode: PaneOpenMode::NewStack,
            url: None,
        });
    app.update();

    assert!(app.world().get::<PaneSplit>(pane).is_some());
    let opened = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(
        opened.iter().map(|r| r.url.as_str()).collect::<Vec<_>>(),
        ["vmux://start/"]
    );
}

#[test]
fn in_pane_existing_in_place_navigates_neighbor_active_stack() {
    let mut app = build_in_pane_app();
    let (_tab, _split, _left, right) = build_pre_split(&mut app);

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            direction: PaneDirection::Right,
            target: PaneTarget::Existing,
            mode: PaneOpenMode::InPlace,
            url: Some("https://new".into()),
        });
    app.update();

    let collected = app.world().resource::<InPaneCollectedSpawns>();
    assert_eq!(collected.0.len(), 1);
    match &collected.0[0] {
        PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url,
            ..
        } => {
            assert_eq!(url, "https://new");
            let stack_parent = app.world().get::<ChildOf>(*stack).map(|c| c.get()).unwrap();
            assert_eq!(
                stack_parent, right,
                "should navigate the existing right pane's stack"
            );
        }
        other => panic!("expected PageOpenRequest, got {other:?}"),
    }
}

#[test]
fn in_pane_existing_new_stack_adds_stack_to_neighbor() {
    let mut app = build_in_pane_app();
    let (_tab, _split, _left, right) = build_pre_split(&mut app);

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            direction: PaneDirection::Right,
            target: PaneTarget::Existing,
            mode: PaneOpenMode::NewStack,
            url: Some("https://x".into()),
        });
    app.update();

    let collected = app.world().resource::<InPaneCollectedSpawns>();
    assert_eq!(collected.0.len(), 1);
    let new_stack = match &collected.0[0] {
        PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url,
            ..
        } => {
            assert_eq!(url, "https://x");
            let stack_parent = app.world().get::<ChildOf>(*stack).map(|c| c.get()).unwrap();
            assert_eq!(stack_parent, right);
            *stack
        }
        other => panic!("expected PageOpenRequest, got {other:?}"),
    };

    app.update();

    let right_stacks: Vec<Entity> = app
        .world()
        .get::<Children>(right)
        .map(|c| {
            c.iter()
                .filter(|e| app.world().get::<Stack>(*e).is_some())
                .collect()
        })
        .unwrap_or_default();
    assert_eq!(right_stacks.len(), 2, "right pane should now have 2 stacks");
    assert!(right_stacks.contains(&new_stack));
}

#[test]
fn in_pane_existing_falls_back_to_new_split_when_no_sibling() {
    let mut app = build_in_pane_app();
    let (_tab, pane, _stack) = build_single_pane(&mut app);

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            direction: PaneDirection::Right,
            target: PaneTarget::Existing,
            mode: PaneOpenMode::InPlace,
            url: Some("https://x".into()),
        });
    app.update();

    assert!(
        app.world().get::<PaneSplit>(pane).is_some(),
        "should have fallen back to splitting"
    );

    let collected = app.world().resource::<InPaneCollectedSpawns>();
    assert_eq!(collected.0.len(), 1);
    assert_eq!(collected.0[0].url, "https://x");
}

#[test]
fn in_pane_new_split_left_and_top_insert_new_pane_before_existing() {
    for (direction, expected_split) in [
        (PaneDirection::Left, PaneSplitDirection::Row),
        (PaneDirection::Top, PaneSplitDirection::Column),
    ] {
        let mut app = build_in_pane_app();
        let (_tab, pane, existing_stack) = build_single_pane(&mut app);

        app.world_mut()
            .resource_mut::<Messages<OpenRequest>>()
            .write(OpenRequest {
                direction,
                target: PaneTarget::NewSplit,
                mode: PaneOpenMode::NewStack,
                url: Some("https://before".into()),
            });
        app.update();

        assert_eq!(
            app.world().get::<PaneSplit>(pane).unwrap().direction,
            expected_split
        );
        let children: Vec<Entity> = app
            .world()
            .get::<Children>(pane)
            .unwrap()
            .iter()
            .filter(|e| app.world().get::<Pane>(*e).is_some())
            .collect();
        assert_eq!(children.len(), 2);

        let collected = app.world().resource::<InPaneCollectedSpawns>();
        assert_eq!(collected.0.len(), 1);
        let PageOpenTarget::Stack(new_stack) = collected.0[0].target else {
            panic!("expected stack target");
        };
        assert_eq!(
            app.world().get::<ChildOf>(new_stack).map(Relationship::get),
            Some(children[0])
        );
        assert_eq!(
            app.world()
                .get::<ChildOf>(existing_stack)
                .map(Relationship::get),
            Some(children[1])
        );
        assert!(
            app.world().get::<LastActivatedAt>(children[0]).unwrap().0
                > app.world().get::<LastActivatedAt>(children[1]).unwrap().0
        );
    }
}

#[test]
fn in_pane_existing_updates_last_activated_at_on_target_pane() {
    let mut app = build_in_pane_app();
    let (_tab, _split, left, right) = build_pre_split(&mut app);

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest {
            direction: PaneDirection::Right,
            target: PaneTarget::Existing,
            mode: PaneOpenMode::InPlace,
            url: Some("https://focused".into()),
        });
    app.update();

    let left_at = app.world().get::<LastActivatedAt>(left).unwrap().0;
    let right_at = app.world().get::<LastActivatedAt>(right).unwrap().0;
    assert!(right_at > left_at);
}
