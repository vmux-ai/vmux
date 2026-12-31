use super::*;
use crate::tab::{Tab, TabBundle};
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::Commands;
use vmux_api::open_target::PaneDirection;
use vmux_ecs::Active;

#[test]
fn auto_browser_reuses_bucket_before_terminal_splits_existing_tail() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let browser_pane =
        place_pane_with_url(&mut app, tab, 1, Vec2::new(800.0, 600.0), "https://a.com");
    let file_pane = place_pane_with_url(&mut app, tab, 9, Vec2::new(800.0, 600.0), "file:///x.rs");

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: file_pane,
            direction: None,
            url: "https://github.com/vmux-ai/vmux".into(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.update();

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: file_pane,
            direction: None,
            url: "vmux://terminal/".into(),
            request_id: Some([1u8; 16]),
            focus: false,
        });
    app.update();

    let requests = page_open_requests(&app);
    let parent_for_url = |url: &str| -> Entity {
        requests
            .iter()
            .find_map(|request| match &request.target {
                PageOpenTarget::Stack(stack) if request.url == url => app
                    .world()
                    .get::<ChildOf>(*stack)
                    .map(|parent| parent.get()),
                _ => None,
            })
            .unwrap()
    };
    let github_parent = parent_for_url("https://github.com/vmux-ai/vmux");
    let terminal_parent = parent_for_url("vmux://terminal/");

    assert!(
        app.world().get::<PaneSplit>(browser_pane).is_none(),
        "new browser URL should stack in the existing browser pane"
    );
    assert_eq!(
        github_parent, browser_pane,
        "new browser URL should stack in the existing browser pane"
    );
    assert!(
        app.world().get::<PaneSplit>(file_pane).is_some(),
        "terminal should split the current file tail"
    );
    assert_eq!(
        app.world().get::<ChildOf>(terminal_parent).unwrap().get(),
        file_pane,
        "terminal should split the current file tail"
    );
}

#[test]
fn auto_browser_reuses_bucket_before_same_batch_terminal_splits_existing_tail() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let browser_pane =
        place_pane_with_url(&mut app, tab, 1, Vec2::new(800.0, 600.0), "https://a.com");
    let file_pane = place_pane_with_url(&mut app, tab, 9, Vec2::new(800.0, 600.0), "file:///x.rs");

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: file_pane,
            direction: None,
            url: "https://github.com/vmux-ai/vmux".into(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: file_pane,
            direction: None,
            url: "vmux://terminal/".into(),
            request_id: Some([1u8; 16]),
            focus: false,
        });
    app.update();

    let requests = page_open_requests(&app);
    let parent_for_url = |url: &str| -> Entity {
        requests
            .iter()
            .find_map(|request| match &request.target {
                PageOpenTarget::Stack(stack) if request.url == url => app
                    .world()
                    .get::<ChildOf>(*stack)
                    .map(|parent| parent.get()),
                _ => None,
            })
            .unwrap()
    };
    let github_parent = parent_for_url("https://github.com/vmux-ai/vmux");
    let terminal_parent = parent_for_url("vmux://terminal/");

    assert!(
        app.world().get::<PaneSplit>(browser_pane).is_none(),
        "new browser URL should stack in the existing browser pane"
    );
    assert_eq!(
        github_parent, browser_pane,
        "new browser URL should stack in the existing browser pane"
    );
    assert!(
        app.world().get::<PaneSplit>(file_pane).is_some(),
        "terminal should split the current file tail"
    );
    assert_eq!(
        app.world().get::<ChildOf>(terminal_parent).unwrap().get(),
        file_pane,
        "terminal should split the current file tail"
    );
}

#[test]
fn forced_split_anchor_keeps_current_tail_when_browser_reuses_bucket() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let browser_pane =
        place_pane_with_url(&mut app, tab, 1, Vec2::new(800.0, 600.0), "https://a.com");
    let file_pane = place_pane_with_url(&mut app, tab, 9, Vec2::new(800.0, 600.0), "file:///x.rs");

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: file_pane,
            direction: None,
            url: "https://github.com/vmux-ai/vmux".into(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.update();

    let requests = page_open_requests(&app);
    let github_parent = requests
        .iter()
        .find_map(|request| match &request.target {
            PageOpenTarget::Stack(stack) if request.url == "https://github.com/vmux-ai/vmux" => app
                .world()
                .get::<ChildOf>(*stack)
                .map(|parent| parent.get()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        github_parent, browser_pane,
        "new browser URL should reuse the existing browser pane"
    );

    app.insert_resource(SplitAnchorInput { anchor: file_pane })
        .init_resource::<SplitAnchorOut>()
        .add_observer(split_anchor_placed)
        .add_systems(
            Update,
            split_anchor_test_sys.before(crate::placement::PlacementCommitSet),
        );
    app.update();

    assert_eq!(app.world().resource::<SplitAnchorOut>().0, Some(file_pane));
}

#[test]
fn forced_split_anchor_ignores_exact_reused_browser_page() {
    let mut app = open_beside_app();
    let space = app.world_mut().spawn((crate::space::Space, Active)).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            Active,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let browser_pane = place_pane_with_url(
        &mut app,
        tab,
        1,
        Vec2::new(800.0, 600.0),
        "https://github.com/vmux-ai/vmux",
    );
    let file_pane = place_pane_with_url(&mut app, tab, 9, Vec2::new(800.0, 600.0), "file:///x.rs");

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: file_pane,
            direction: None,
            url: "https://github.com/vmux-ai/vmux".into(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.update();

    app.insert_resource(SplitAnchorInput { anchor: file_pane })
        .init_resource::<SplitAnchorOut>()
        .add_observer(split_anchor_placed)
        .add_systems(
            Update,
            split_anchor_test_sys.before(crate::placement::PlacementCommitSet),
        );
    app.update();

    assert!(
        app.world().get::<PaneSplit>(browser_pane).is_none(),
        "exact browser reuse must not split the existing browser pane"
    );
    assert_eq!(app.world().resource::<SplitAnchorOut>().0, Some(file_pane));
}

#[derive(Resource)]
struct SplitAnchorInput {
    anchor: Entity,
}

#[derive(Resource, Default)]
struct SplitAnchorOut(Option<Entity>);

fn split_anchor_test_sys(input: Res<SplitAnchorInput>, mut commands: Commands) {
    let stack = commands
        .spawn((StackBundle::default(), LastActivatedAt(0)))
        .id();
    let operation = commands
        .spawn(vmux_ecs::OperationBundle::try_new("test.placement.primary_anchor").unwrap())
        .id();
    commands.trigger(crate::placement::PlaceStackRequest {
        operation,
        stack,
        anchor: input.anchor,
        url: String::new(),
        direction: None,
        automatic: false,
        primary_anchor: true,
        focus: false,
    });
}

fn split_anchor_placed(
    event: On<crate::placement::StackPlaced>,
    mut out: ResMut<SplitAnchorOut>,
    mut commands: Commands,
) {
    out.0 = event.result.as_ref().ok().copied();
    commands.entity(event.operation).despawn();
}

#[derive(Resource)]
struct SpiralInput {
    anchor: Entity,
    url: String,
}

#[derive(Resource, Default)]
struct SpiralOut(Option<Entity>);

fn spiral_test_sys(input: Res<SpiralInput>, mut commands: Commands) {
    let stack = commands
        .spawn((StackBundle::default(), LastActivatedAt(0)))
        .insert(PageMetadata {
            url: input.url.clone(),
            ..Default::default()
        })
        .id();
    let operation = commands
        .spawn(vmux_ecs::OperationBundle::try_new("test.placement.spiral").unwrap())
        .id();
    commands.trigger(crate::placement::PlaceStackRequest {
        operation,
        stack,
        anchor: input.anchor,
        url: input.url.clone(),
        direction: None,
        automatic: true,
        primary_anchor: false,
        focus: false,
    });
}

fn spiral_placed(
    event: On<crate::placement::StackPlaced>,
    mut out: ResMut<SpiralOut>,
    mut commands: Commands,
) {
    out.0 = event.result.as_ref().ok().copied();
    commands.entity(event.operation).despawn();
}

struct SpiralFixture {
    app: App,
    agent: Entity,
}

impl SpiralFixture {
    fn new(anchor_url: &str, other: Option<(&str, u64, Vec2)>) -> Self {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .init_resource::<SpiralOut>()
            .add_plugins(crate::placement::PlacementPlugin)
            .add_observer(spiral_placed)
            .add_systems(
                Update,
                spiral_test_sys.before(crate::placement::PlacementCommitSet),
            );
        register_placement_pages(&mut app);
        let space = app.world_mut().spawn((crate::space::Space, Active)).id();
        let tab = app
            .world_mut()
            .spawn((
                Tab::default(),
                Active,
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                ChildOf(space),
            ))
            .id();
        let agent = place_pane_with_url(&mut app, tab, 1, Vec2::new(800.0, 900.0), anchor_url);
        if let Some((url, seq, size)) = other {
            place_pane_with_url(&mut app, tab, seq, size, url);
        }
        Self { app, agent }
    }
}

#[test]
fn run_terminal_spirals_off_newest_nonagent_leaf() {
    let SpiralFixture { mut app, agent } = SpiralFixture::new(
        "vmux://sessions/vibe/x",
        Some(("https://a.com", 9, Vec2::new(1600.0, 900.0))),
    );
    let browser = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, Without<PaneSplit>)>()
        .iter(app.world())
        .find(|&e| e != agent)
        .unwrap();
    app.world_mut().insert_resource(SpiralInput {
        anchor: agent,
        url: "vmux://terminal/".into(),
    });
    app.update();

    let split = app
        .world()
        .get::<PaneSplit>(browser)
        .expect("newest non-agent (browser) leaf must split for the new terminal type");
    assert_eq!(
        split.direction,
        PaneSplitDirection::Column,
        "first terminal stacks below the browser"
    );
    assert!(
        app.world().get::<PaneSplit>(agent).is_none(),
        "agent pane untouched"
    );
    let out = app.world().resource::<SpiralOut>().0.unwrap();
    assert_ne!(out, browser, "returns the new leaf, not the split node");
}

#[test]
fn run_terminal_adds_tab_to_existing_terminal_stack() {
    let SpiralFixture { mut app, agent } = SpiralFixture::new(
        "vmux://sessions/vibe/x",
        Some(("vmux://terminal/7", 9, Vec2::new(1600.0, 900.0))),
    );
    let term_pane = app
        .world_mut()
        .query_filtered::<Entity, (With<Pane>, Without<PaneSplit>)>()
        .iter(app.world())
        .find(|&e| e != agent)
        .unwrap();
    app.world_mut().insert_resource(SpiralInput {
        anchor: agent,
        url: "vmux://terminal/".into(),
    });
    app.update();

    assert!(
        app.world().get::<PaneSplit>(term_pane).is_none(),
        "existing terminal stack must not split"
    );
    assert_eq!(
        app.world().resource::<SpiralOut>().0,
        Some(term_pane),
        "new terminal tabs into the existing terminal pane"
    );
}

#[test]
fn open_beside_splits_the_given_pane() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<OpenBesideRequest>()
        .add_message::<PageOpenRequest>()
        .add_message::<LauncherDismissRequest>()
        .add_plugins(BesideOpenPlugin);
    app.world_mut().spawn(SpawnCounter::default());
    let tab = app.world_mut().spawn(TabBundle::default()).id();
    let anchor_pane = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    app.world_mut().spawn((
        StackBundle::default(),
        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ChildOf(anchor_pane),
    ));

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: anchor_pane,
            direction: Some(PaneDirection::Right),
            url: "vmux://terminal/".into(),
            request_id: Some([0u8; 16]),
            focus: true,
        });
    app.update();

    let world = app.world_mut();
    assert!(world.get::<PaneSplit>(anchor_pane).is_some());
    let kids = world.entity(anchor_pane).get::<Children>().unwrap();
    assert_eq!(kids.iter().count(), 2);
}

#[test]
fn open_beside_with_focus_false_leaves_new_stack_unactivated() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<OpenBesideRequest>()
        .add_message::<PageOpenRequest>()
        .add_message::<LauncherDismissRequest>()
        .add_plugins(BesideOpenPlugin);
    app.world_mut().spawn(SpawnCounter::default());
    let tab = app.world_mut().spawn(TabBundle::default()).id();
    let anchor_pane = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    app.world_mut().spawn((
        StackBundle::default(),
        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ChildOf(anchor_pane),
    ));

    app.world_mut()
        .resource_mut::<Messages<OpenBesideRequest>>()
        .write(OpenBesideRequest {
            pane: anchor_pane,
            direction: Some(PaneDirection::Right),
            url: "vmux://terminal/".into(),
            request_id: Some([0u8; 16]),
            focus: false,
        });
    app.update();

    let world = app.world_mut();
    let mut stacks = world.query_filtered::<&LastActivatedAt, With<Stack>>();
    let unactivated = stacks.iter(world).filter(|la| la.0 == 0).count();
    assert_eq!(
        unactivated, 1,
        "focus:false leaves exactly the new stack un-activated (ts 0) so focus stays put"
    );
}

#[test]
fn batched_open_beside_makes_no_empty_panes() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<OpenBesideRequest>()
        .add_message::<PageOpenRequest>()
        .add_message::<LauncherDismissRequest>()
        .add_plugins(BesideOpenPlugin);
    app.world_mut().spawn(SpawnCounter::default());
    let tab = app.world_mut().spawn(TabBundle::default()).id();
    let anchor_pane = app
        .world_mut()
        .spawn((
            PaneBundle::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    app.world_mut().spawn((
        StackBundle::default(),
        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ChildOf(anchor_pane),
    ));

    for direction in [
        PaneDirection::Right,
        PaneDirection::Bottom,
        PaneDirection::Left,
    ] {
        app.world_mut()
            .resource_mut::<Messages<OpenBesideRequest>>()
            .write(OpenBesideRequest {
                pane: anchor_pane,
                direction: Some(direction),
                url: "vmux://terminal/".into(),
                request_id: Some([0u8; 16]),
                focus: false,
            });
    }
    app.update();

    assert!(
        app.world().get::<PaneSplit>(anchor_pane).is_some(),
        "anchor becomes a split"
    );
    let children: Vec<Entity> = app
        .world()
        .get::<Children>(anchor_pane)
        .expect("anchor has children")
        .iter()
        .collect();
    assert_eq!(
        children.len(),
        4,
        "anchor holds the stack-holder + three terminal leaves, with no orphaned empty panes"
    );
    for child in children {
        let has_stack = app
            .world()
            .get::<Children>(child)
            .is_some_and(|cc| cc.iter().any(|e| app.world().get::<Stack>(e).is_some()));
        assert!(
            has_stack,
            "every child pane has a stack; none is an empty orphan"
        );
    }
}
