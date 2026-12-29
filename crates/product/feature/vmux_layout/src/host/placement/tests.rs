use super::*;
use crate::active::ActivePlugin;
use crate::pane::PaneBundle;
use crate::stack::StackBundle;
use bevy_math::prelude::*;
use bevy_window::Window;
use vmux_cef::prelude::HostWindow;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::PageMetadata;
use vmux_ecs::page::{PageManifest, PagePlacement};
use vmux_flex::ComputedNode;

#[derive(Resource, Default)]
struct Results(Vec<(Entity, Entity, Result<Entity, String>)>);

struct Fixture {
    app: App,
    pane: Entity,
    space: Entity,
    window: Entity,
}

impl Fixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            PlacementPlugin,
        ))
        .init_resource::<Results>()
        .add_observer(Self::receive);
        let window = app.world_mut().spawn(Window::default()).id();
        let space = app
            .world_mut()
            .spawn((crate::space::Space, HostWindow(window), ChildOf(window)))
            .id();
        let tab = app
            .world_mut()
            .spawn((crate::tab::Tab::default(), ChildOf(space)))
            .id();
        let pane = app
            .world_mut()
            .spawn((
                PaneBundle::default(),
                crate::pane::SpawnSeq(1),
                ComputedNode {
                    size: Vec2::new(1200.0, 800.0),
                    ..Default::default()
                },
                ChildOf(tab),
            ))
            .id();
        app.update();
        Self {
            app,
            pane,
            space,
            window,
        }
    }

    fn receive(event: On<StackPlaced>, mut results: ResMut<Results>) {
        results
            .0
            .push((event.operation, event.stack, event.result.clone()));
    }

    fn place(
        &mut self,
        anchor: Entity,
        direction: Option<PaneDirection>,
        focus: bool,
    ) -> (Entity, Entity) {
        let stack = self
            .app
            .world_mut()
            .spawn((StackBundle::default(),))
            .insert(PageMetadata {
                url: "https://example.com".into(),
                ..Default::default()
            })
            .id();
        let operation = self
            .app
            .world_mut()
            .spawn(OperationBundle::try_new("test.place-stack").unwrap())
            .id();
        self.app.world_mut().trigger(PlaceStackRequest {
            operation,
            stack,
            anchor,
            url: "https://example.com".into(),
            direction,
            automatic: false,
            primary_anchor: false,
            focus,
        });
        self.app.world_mut().flush();
        (operation, stack)
    }

    fn register_page(&mut self, route: &'static str, group: &'static str) {
        self.app.world_mut().spawn(PageManifest {
            route,
            url: route,
            asset_host: group,
            owns_subtree: false,
            title: group,
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: None,
            command_bar: false,
            startup: false,
            reports_title: false,
            placement: PagePlacement {
                group,
                refresh: true,
                ..PagePlacement::DEFAULT
            },
        });
    }
}

#[test]
fn same_frame_splits_read_the_preceding_canonical_children() {
    let mut fixture = Fixture::new();
    let original = fixture
        .app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(fixture.pane)))
        .insert(PageMetadata {
            url: "https://original.example".into(),
            ..Default::default()
        })
        .id();
    let (_, first) = fixture.place(fixture.pane, Some(PaneDirection::Right), false);
    let (_, second) = fixture.place(fixture.pane, Some(PaneDirection::Right), false);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<crate::pane::PaneSplit>(fixture.pane)
            .is_some()
    );
    let original_pane = fixture
        .app
        .world()
        .get::<ChildOf>(original)
        .unwrap()
        .parent();
    let first_pane = fixture.app.world().get::<ChildOf>(first).unwrap().parent();
    let second_pane = fixture.app.world().get::<ChildOf>(second).unwrap().parent();
    assert_ne!(original_pane, first_pane);
    assert_ne!(first_pane, second_pane);
    for pane in [original_pane, first_pane, second_pane] {
        assert_eq!(
            fixture.app.world().get::<ChildOf>(pane).unwrap().parent(),
            fixture.pane
        );
    }
    assert_eq!(fixture.app.world().resource::<Results>().0.len(), 2);
}

#[test]
fn canceled_or_replaced_scope_refuses_before_topology_mutation() {
    for replace in [false, true] {
        let mut fixture = Fixture::new();
        let (operation, stack) = fixture.place(fixture.pane, Some(PaneDirection::Right), true);
        if replace {
            let other = fixture.app.world_mut().spawn(crate::space::Space).id();
            fixture
                .app
                .world_mut()
                .entity_mut(fixture.pane)
                .insert(ChildOf(other));
        } else {
            fixture
                .app
                .world_mut()
                .entity_mut(operation)
                .insert(OperationState::Canceled);
        }
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<crate::pane::PaneSplit>(fixture.pane)
                .is_none()
        );
        assert!(fixture.app.world().get::<ChildOf>(stack).is_none());
        assert!(fixture.app.world().resource::<Results>().0[0].2.is_err());
    }
}

#[test]
fn focus_false_preserves_existing_activity_on_current_stack_and_pane() {
    let mut fixture = Fixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.pane)
        .insert(LastActivatedAt(7));
    let (_, stack) = fixture.place(fixture.pane, None, false);
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<ChildOf>(stack).unwrap().parent(),
        fixture.pane
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LastActivatedAt>(fixture.pane)
            .unwrap()
            .0,
        7
    );
}

#[test]
fn late_window_retirement_does_not_allocate_a_split() {
    let mut fixture = Fixture::new();
    fixture.place(fixture.pane, Some(PaneDirection::Right), false);
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.space)
        .remove::<ChildOf>();
    fixture.app.world_mut().despawn(fixture.window);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<crate::pane::PaneSplit>(fixture.pane)
            .is_none()
    );
    assert!(fixture.app.world().resource::<Results>().0[0].2.is_err());
}

#[test]
fn a_transferred_stack_is_preserved_and_refused_before_split() {
    let mut fixture = Fixture::new();
    let (_, stack) = fixture.place(fixture.pane, Some(PaneDirection::Right), false);
    let tab = fixture
        .app
        .world()
        .get::<ChildOf>(fixture.pane)
        .unwrap()
        .parent();
    let destination = fixture
        .app
        .world_mut()
        .spawn((PaneBundle::default(), ChildOf(tab)))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(stack)
        .insert(ChildOf(destination));
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<crate::pane::PaneSplit>(fixture.pane)
            .is_none()
    );
    assert_eq!(
        fixture.app.world().get::<ChildOf>(stack).unwrap().parent(),
        destination
    );
    assert!(fixture.app.world().resource::<Results>().0[0].2.is_err());
    fixture.app.world_mut().write_message(OpenBesideRequest {
        pane: fixture.pane,
        direction: None,
        url: "https://example.com".into(),
        request_id: Some([0; 16]),
        focus: false,
    });
    fixture.app.update();
    let world = fixture.app.world_mut();
    assert_eq!(
        world
            .query_filtered::<Entity, With<Stack>>()
            .iter(world)
            .count(),
        1
    );
}

#[test]
fn a_focused_new_split_activates_the_owning_tab_in_the_input_frame() {
    let mut fixture = Fixture::new();
    fixture.app.add_plugins(ActivePlugin);
    let tab = fixture
        .app
        .world()
        .get::<ChildOf>(fixture.pane)
        .unwrap()
        .parent();
    let (_, stack) = fixture.place(fixture.pane, Some(PaneDirection::Right), true);
    fixture.app.update();
    let pane = fixture.app.world().get::<ChildOf>(stack).unwrap().parent();
    for entity in [stack, pane, tab] {
        assert!(
            fixture
                .app
                .world()
                .get::<vmux_ecs::Active>(entity)
                .is_some()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<LastActivatedAt>(entity)
                .is_some_and(|activated| activated.0 > 0)
        );
    }
}

#[test]
fn open_beside_stacks_in_active_pane_when_container_is_narrow() {
    for direction in [None, Some(PaneDirection::Right)] {
        let mut fixture = Fixture::new();
        fixture.register_page("file://", "files");
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.pane)
            .insert(ComputedNode {
                size: Vec2::new(840.0, 760.0),
                ..Default::default()
            });
        fixture
            .app
            .world_mut()
            .spawn((StackBundle::default(), ChildOf(fixture.pane)))
            .insert(PageMetadata {
                url: "https://original.example".into(),
                ..Default::default()
            });
        fixture.app.world_mut().write_message(OpenBesideRequest {
            pane: fixture.pane,
            direction,
            url: "file:///repo/main.rs".into(),
            request_id: Some([0; 16]),
            focus: true,
        });

        fixture.app.update();

        assert!(
            fixture
                .app
                .world()
                .get::<crate::pane::PaneSplit>(fixture.pane)
                .is_none(),
            "narrow container must stack instead of forcing a 2-pane split (direction={direction:?})"
        );
        let stacks: Vec<Entity> = fixture
            .app
            .world()
            .get::<Children>(fixture.pane)
            .unwrap()
            .iter()
            .filter(|child| fixture.app.world().get::<Stack>(*child).is_some())
            .collect();
        assert_eq!(stacks.len(), 2);
    }
}

#[test]
fn open_beside_splits_when_container_fits_two_panes() {
    let mut fixture = Fixture::new();
    fixture.register_page("file://", "files");
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.pane)
        .insert(ComputedNode {
            size: Vec2::new(1140.0, 800.0),
            ..Default::default()
        });
    fixture
        .app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(fixture.pane)))
        .insert(PageMetadata {
            url: "https://original.example".into(),
            ..Default::default()
        });
    fixture.app.world_mut().write_message(OpenBesideRequest {
        pane: fixture.pane,
        direction: None,
        url: "file:///repo/main.rs".into(),
        request_id: Some([0; 16]),
        focus: true,
    });

    fixture.app.update();

    let split = fixture
        .app
        .world()
        .get::<crate::pane::PaneSplit>(fixture.pane)
        .expect("wide container should split beside");
    assert_eq!(split.direction, crate::pane::PaneSplitDirection::Row);
}

#[test]
fn automatic_stack_placement_avoids_splitting_narrow_tab() {
    let mut fixture = Fixture::new();
    fixture.register_page("vmux://terminal/", "terminal");
    let tab = fixture
        .app
        .world()
        .get::<ChildOf>(fixture.pane)
        .unwrap()
        .parent();
    fixture
        .app
        .world_mut()
        .entity_mut(tab)
        .insert(ComputedNode {
            size: Vec2::new(900.0, 800.0),
            ..Default::default()
        });
    fixture
        .app
        .world_mut()
        .spawn((StackBundle::default(), ChildOf(fixture.pane)))
        .insert(PageMetadata {
            url: "https://original.example".into(),
            ..Default::default()
        });
    let stack = fixture
        .app
        .world_mut()
        .spawn((StackBundle::default(),))
        .insert(PageMetadata {
            url: "vmux://terminal/".into(),
            ..Default::default()
        })
        .id();
    let operation = fixture
        .app
        .world_mut()
        .spawn(OperationBundle::try_new("test.place-narrow").unwrap())
        .id();
    fixture.app.world_mut().trigger(PlaceStackRequest {
        operation,
        stack,
        anchor: fixture.pane,
        url: "vmux://terminal/".into(),
        direction: None,
        automatic: true,
        primary_anchor: false,
        focus: true,
    });

    fixture.app.update();

    assert!(
        fixture
            .app
            .world()
            .get::<crate::pane::PaneSplit>(fixture.pane)
            .is_none()
    );
    assert_eq!(
        fixture.app.world().get::<ChildOf>(stack).unwrap().parent(),
        fixture.pane
    );
}
