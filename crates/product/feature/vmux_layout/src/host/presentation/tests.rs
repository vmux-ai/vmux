use bevy_math::prelude::*;
use std::time::{Duration, Instant};
use vmux_ecs::time::TimePlugin;

use bevy_ecs::message::Messages;
use vmux_cef::prelude::HostWindow;
use vmux_contract::PageNavigation;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::{Active, PageMetadata, PageOpenId, PagePresented};
use vmux_flex::prelude::*;

use crate::hosted_page::{SurfaceBlocked, SurfaceHandoff, SurfacePresentationReady};
use crate::page_slot::{Current as SlotCurrent, PageSlotPlugin, Transition as SlotTransition};
use crate::pane::Pane;
use crate::space::Space;
use crate::stack::StackBundle;
use crate::tab::{TabBundle, TabWorkspace};
use crate::toggle::LayoutTransition;

use super::motion::RectMotion;
use super::*;

fn retiring_transition(
    outgoing: Entity,
    retire: Entity,
    pending: Option<&Transition>,
) -> Transition {
    Transition::from((outgoing, retire, pending))
}

fn with_retired(transition: Transition, entity: Entity) -> Transition {
    Transition::from((transition, entity))
}

fn core_plugins() -> (TaskPoolPlugin, bevy_time::TimePlugin, TimePlugin) {
    (TaskPoolPlugin::default(), bevy_time::TimePlugin, TimePlugin)
}

#[derive(Component)]
struct NativeReuseCandidate;

fn present_native_fixture(
    candidates: Query<Entity, With<NativeReuseCandidate>>,
    mut reused: MessageWriter<NativeSurfaceReused>,
    mut commands: Commands,
) {
    for surface in &candidates {
        commands
            .entity(surface)
            .insert((PagePresented, SurfacePresentationReady))
            .remove::<NativeReuseCandidate>();
        reused.write(NativeSurfaceReused { surface });
    }
}

struct NativeSelectionFixture {
    app: App,
    incoming: Entity,
    outgoing: Entity,
    surfaces: Vec<Entity>,
}

impl NativeSelectionFixture {
    fn new(tab: bool, proofs: &[bool]) -> Self {
        let mut app = App::new();
        app.add_plugins((core_plugins(), PresentationPlugin))
            .add_systems(
                PostUpdate,
                present_native_fixture
                    .in_set(NativePresentationSet::Place)
                    .after(LayoutSystems::Layout),
            );
        let (incoming, outgoing) = if tab {
            let outgoing = app.world_mut().spawn(Tab::default()).id();
            let incoming = app
                .world_mut()
                .spawn((Tab::default(), Active, Transition::from(outgoing)))
                .id();
            (incoming, outgoing)
        } else {
            let outgoing = app.world_mut().spawn(Stack::default()).id();
            let incoming = app
                .world_mut()
                .spawn((Stack::default(), Active, Transition::from(outgoing)))
                .id();
            (incoming, outgoing)
        };
        let mut surfaces = Vec::new();
        for proof in proofs {
            let stack = if tab {
                let pane = app.world_mut().spawn((Pane, ChildOf(incoming))).id();
                app.world_mut()
                    .spawn((Stack::default(), Active, ChildOf(pane)))
                    .id()
            } else {
                incoming
            };
            let surface = app
                .world_mut()
                .spawn((Browser, HostsPage, PageReady, ChildOf(stack)))
                .id();
            if *proof {
                app.world_mut()
                    .entity_mut(surface)
                    .insert(NativeReuseCandidate);
            } else {
                app.world_mut()
                    .entity_mut(surface)
                    .insert((PagePresented, SurfacePresentationReady));
            }
            app.world_mut().entity_mut(stack).insert(SlotCurrent {
                surface: Some(surface),
                metadata: PageMetadata::default(),
            });
            surfaces.push(surface);
        }
        Self {
            app,
            incoming,
            outgoing,
            surfaces,
        }
    }
}

#[test]
fn cached_native_selection_commits_after_placement_in_the_same_frame() {
    for tab in [false, true] {
        let mut fixture = NativeSelectionFixture::new(tab, &[true]);

        fixture.app.update();

        assert!(
            fixture
                .app
                .world()
                .get::<Transition>(fixture.incoming)
                .is_none()
        );
        assert_eq!(
            fixture.app.world().get::<Layer>(fixture.incoming),
            Some(&Layer::Current)
        );
        assert_eq!(
            fixture.app.world().get::<Layer>(fixture.outgoing),
            Some(&Layer::Hidden)
        );
        assert_eq!(
            fixture
                .app
                .world_mut()
                .resource_mut::<Messages<NativeSelectionCommitted>>()
                .drain()
                .count(),
            1
        );
    }
}

#[test]
fn native_tab_selection_waits_for_every_active_stack_to_be_reused() {
    let mut fixture = NativeSelectionFixture::new(true, &[true, false]);

    fixture.app.update();

    assert!(
        fixture
            .app
            .world()
            .get::<Transition>(fixture.incoming)
            .is_some()
    );
    assert_eq!(
        fixture.app.world().get::<Layer>(fixture.outgoing),
        Some(&Layer::Retained)
    );
}

#[test]
fn native_reuse_cannot_release_a_blocked_surface_or_a_retiring_transition() {
    for retiring in [false, true] {
        let mut fixture = NativeSelectionFixture::new(false, &[true]);
        if retiring {
            fixture
                .app
                .world_mut()
                .entity_mut(fixture.incoming)
                .insert(retiring_transition(
                    fixture.outgoing,
                    fixture.outgoing,
                    None,
                ));
            fixture
                .app
                .world_mut()
                .entity_mut(fixture.outgoing)
                .insert(Retiring);
        } else {
            fixture
                .app
                .world_mut()
                .entity_mut(fixture.surfaces[0])
                .insert(SurfaceBlocked);
        }

        fixture.app.update();

        assert!(
            fixture
                .app
                .world()
                .get::<Transition>(fixture.incoming)
                .is_some()
        );
        assert_eq!(
            fixture.app.world().get::<Layer>(fixture.incoming),
            Some(&Layer::Incoming)
        );
        assert_eq!(
            fixture.app.world().get::<Layer>(fixture.outgoing),
            Some(&Layer::Retained)
        );
    }
}

#[test]
fn hidden_panes_clear_motion_and_restore_their_rectangle_immediately() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let node = ComputedNode {
        size: Vec2::new(100.0, 80.0),
        center: Vec2::new(50.0, 40.0),
        ..Default::default()
    };
    let pane = app.world_mut().spawn((Pane, node)).id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), node, StackRect(node), ChildOf(pane)))
        .id();
    app.update();
    app.world_mut()
        .entity_mut(pane)
        .insert(ComputedNode::default());
    app.world_mut().entity_mut(stack).insert(RectMotion {
        from: node,
        target: node,
        started: Duration::ZERO,
        window: None,
    });
    app.update();
    assert!(NodeRect::from(app.world().get::<StackRect>(stack).unwrap().0).is_empty());
    assert!(app.world().get::<RectMotion>(stack).is_none());
    app.world_mut().entity_mut(pane).insert(node);
    app.update();
    let presented = app.world().get::<StackRect>(stack).unwrap().0;
    assert_eq!(presented.center, node.center);
    assert_eq!(presented.size, node.size);
    assert!(app.world().get::<RectMotion>(stack).is_none());
}

#[test]
fn finishing_a_layout_transition_commits_its_final_rectangle_without_another_animation() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let window = app.world_mut().spawn(LayoutTransition::finished()).id();
    let root = app
        .world_mut()
        .spawn((HostWindow(window), crate::window::WindowHost(window)))
        .id();
    let before = ComputedNode {
        size: Vec2::new(100.0, 80.0),
        center: Vec2::new(50.0, 40.0),
        ..Default::default()
    };
    let pane = app.world_mut().spawn((Pane, before, ChildOf(root))).id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), before, StackRect(before), ChildOf(pane)))
        .id();
    app.update();
    let after = ComputedNode {
        center: Vec2::new(250.0, 90.0),
        size: Vec2::new(200.0, 100.0),
        ..Default::default()
    };
    app.world_mut()
        .entity_mut(window)
        .remove::<LayoutTransition>();
    app.world_mut().entity_mut(pane).insert(after);
    app.update();
    let presented = app.world().get::<StackRect>(stack).unwrap().0;
    assert_eq!(presented.center, after.center);
    assert_eq!(presented.size, after.size);
    assert!(app.world().get::<RectMotion>(stack).is_none());
}

#[test]
fn stack_rectangles_move_and_resize_from_the_presented_position() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let from = ComputedNode {
        center: Vec2::new(50.0, 40.0),
        size: Vec2::new(100.0, 80.0),
        ..Default::default()
    };
    let target = ComputedNode {
        center: Vec2::new(250.0, 90.0),
        size: Vec2::new(200.0, 100.0),
        ..Default::default()
    };
    let pane = app.world_mut().spawn((Pane, target)).id();
    let stack = app
        .world_mut()
        .spawn((Stack::default(), target, StackRect(from), ChildOf(pane)))
        .id();

    app.insert_resource(bevy_time::TimeUpdateStrategy::ManualDuration(
        Duration::from_secs(5),
    ));
    app.update();
    let first_node = app.world().get::<StackRect>(stack).unwrap().0;
    assert_eq!(NodeRect::from(first_node).min(), Vec2::ZERO);
    assert!(app.world().get::<RectMotion>(stack).is_some());

    app.insert_resource(bevy_time::TimeUpdateStrategy::ManualDuration(
        Duration::from_millis(60),
    ));
    app.update();
    let middle_node = app.world().get::<StackRect>(stack).unwrap().0;
    assert!(middle_node.center.distance(Vec2::new(150.0, 65.0)) < 0.001);
    assert!(middle_node.size.distance(Vec2::new(150.0, 90.0)) < 0.001);
    assert!(app.world().get::<RectMotion>(stack).is_some());

    app.update();
    let final_node = app.world().get::<StackRect>(stack).unwrap().0;
    assert!(final_node.center.distance(target.center) < 0.001);
    assert!(final_node.size.distance(target.size) < 0.001);
    assert!(app.world().get::<RectMotion>(stack).is_none());
}

#[test]
fn projection_assigns_one_incoming_and_one_retained_layer() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let outgoing = app.world_mut().spawn(TabBundle::default()).id();
    let incoming = app
        .world_mut()
        .spawn((TabBundle::default(), Active, Transition::from(outgoing)))
        .id();

    app.update();

    assert_eq!(app.world().get::<Layer>(incoming), Some(&Layer::Incoming));
    assert_eq!(app.world().get::<Layer>(outgoing), Some(&Layer::Retained));
}

#[test]
fn newly_added_inactive_tab_is_hidden_without_an_active_change() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    app.world_mut()
        .spawn((Tab::default(), Active, Node::default(), Visibility::Visible));
    app.update();
    let inactive = app
        .world_mut()
        .spawn((Tab::default(), Node::default(), Visibility::Visible))
        .id();

    app.update();

    assert_eq!(
        app.world().get::<Node>(inactive).unwrap().display,
        Display::None
    );
    assert_eq!(
        app.world().get::<Visibility>(inactive),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn replacing_a_transition_keeps_all_commit_obligations() {
    let outgoing = Entity::from_bits(1);
    let first_retire = Entity::from_bits(2);
    let second_retire = Entity::from_bits(3);
    let tab = Entity::from_bits(4);
    let pending = with_reset_tab(retiring_transition(outgoing, first_retire, None), tab);

    let next = retiring_transition(outgoing, second_retire, Some(&pending));

    assert_eq!(next.retire, [second_retire, first_retire]);
    assert_eq!(next.reset_tab, Some(tab));
}

#[test]
fn presented_successor_retires_the_outgoing_item() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let outgoing = app.world_mut().spawn((Stack::default(), Retiring)).id();
    let incoming = app
        .world_mut()
        .spawn((
            Stack::default(),
            Active,
            retiring_transition(outgoing, outgoing, None),
        ))
        .id();
    app.world_mut().spawn((
        Browser,
        PageReady {},
        PagePresented,
        SurfacePresentationReady,
        ChildOf(incoming),
    ));

    app.update();

    assert!(app.world().get_entity(outgoing).is_ok());
    assert!(app.world().get::<Transition>(incoming).is_none());

    app.update();

    assert!(app.world().get_entity(outgoing).is_err());
    assert!(app.world().get::<Transition>(incoming).is_none());
}

#[test]
fn unpresented_successor_retains_the_outgoing_item() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let outgoing = app.world_mut().spawn(Stack::default()).id();
    let incoming = app
        .world_mut()
        .spawn((Stack::default(), Active, Transition::from(outgoing)))
        .id();
    app.world_mut()
        .spawn((Browser, PageReady {}, ChildOf(incoming)));

    app.update();

    assert_eq!(
        app.world().get::<Transition>(incoming),
        Some(&Transition::from(outgoing)),
    );
}

#[test]
fn expired_transition_restores_the_outgoing_branch() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let outgoing = app
        .world_mut()
        .spawn((Stack::default(), Retiring, LastActivatedAt(1)))
        .id();
    let mut transition = Transition::from(outgoing);
    transition.deadline = Instant::now() - Duration::from_millis(1);
    let incoming = app
        .world_mut()
        .spawn((Stack::default(), Active, transition))
        .id();

    app.update();

    assert!(app.world().get::<Transition>(incoming).is_none());
    assert!(app.world().get::<Retiring>(outgoing).is_none());
    assert!(app.world().get::<LastActivatedAt>(outgoing).unwrap().0 > 1);
}

#[test]
fn expired_committed_transition_applies_tab_reset() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "Worktree".into(),
                startup_dir: Some("/tmp/worktree".into()),
            },
            TabWorkspace {
                project_dir: "/tmp/worktree".into(),
            },
        ))
        .id();
    let outgoing = app.world_mut().spawn((Stack::default(), Retiring)).id();
    let mut transition = with_reset_tab(retiring_transition(outgoing, outgoing, None), tab);
    transition.deadline = Instant::now() - Duration::from_millis(1);
    let incoming = app
        .world_mut()
        .spawn((Stack::default(), Active, transition))
        .id();

    app.update();

    assert!(app.world().get::<Transition>(incoming).is_none());
    assert_eq!(app.world().get::<Tab>(tab).unwrap().startup_dir, None);
    assert!(app.world().get::<TabWorkspace>(tab).is_none());
    assert!(app.world().get_entity(outgoing).is_err());
}

#[test]
fn delegated_close_commits_when_the_transition_expires() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let outgoing = app.world_mut().spawn((Stack::default(), Retiring)).id();
    let mut transition = with_retired(Transition::from(outgoing), outgoing);
    transition.deadline = Instant::now() - Duration::from_millis(1);
    let incoming = app
        .world_mut()
        .spawn((Stack::default(), Active, transition))
        .id();

    app.update();

    assert!(app.world().get::<Transition>(incoming).is_none());
    assert!(app.world().get_entity(outgoing).is_err());
}

#[test]
fn hosted_successor_retires_only_after_the_page_slot_commits() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let outgoing = app.world_mut().spawn((Stack::default(), Retiring)).id();
    let incoming = app
        .world_mut()
        .spawn((
            StackBundle::default(),
            Active,
            retiring_transition(outgoing, outgoing, None),
        ))
        .id();
    let surface = app
        .world_mut()
        .spawn((
            Browser,
            HostsPage,
            PageReady {},
            PagePresented,
            ChildOf(incoming),
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(outgoing).is_ok());
    assert!(app.world().get::<Transition>(incoming).is_some());

    app.world_mut().entity_mut(incoming).insert(SlotCurrent {
        surface: Some(surface),
        metadata: PageMetadata::default(),
    });
    for _ in 0..3 {
        app.update();
    }

    assert!(app.world().get_entity(outgoing).is_ok());
    assert!(app.world().get::<Transition>(incoming).is_some());

    app.world_mut()
        .entity_mut(surface)
        .insert(SurfacePresentationReady);
    app.update();
    app.update();
    app.update();

    assert!(app.world().get_entity(outgoing).is_err());
    assert!(app.world().get::<Transition>(incoming).is_none());
}

#[test]
fn retained_stack_surface_cannot_make_the_incoming_stack_ready() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let outgoing = app
        .world_mut()
        .spawn((StackBundle::default(), Retiring))
        .id();
    let surface = app
        .world_mut()
        .spawn((
            Browser,
            HostsPage,
            PageReady {},
            PagePresented,
            SurfacePresentationReady,
            ChildOf(outgoing),
        ))
        .id();
    let incoming = app
        .world_mut()
        .spawn((
            StackBundle::default(),
            Active,
            retiring_transition(outgoing, outgoing, None),
        ))
        .id();
    app.world_mut().entity_mut(incoming).insert(SlotCurrent {
        surface: Some(surface),
        metadata: PageMetadata::default(),
    });

    for _ in 0..3 {
        app.update();
    }

    assert!(app.world().get_entity(outgoing).is_ok());
    assert!(app.world().get::<Transition>(incoming).is_some());
}

#[test]
fn projection_keeps_the_entire_outgoing_chain_visible() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let first = app.world_mut().spawn((Stack::default(),)).id();
    let middle = app
        .world_mut()
        .spawn((Stack::default(), Transition::from(first)))
        .id();
    let incoming = app
        .world_mut()
        .spawn((Stack::default(), Active, Transition::from(middle)))
        .id();

    app.update();

    assert_eq!(app.world().get::<Layer>(incoming), Some(&Layer::Incoming));
    assert_eq!(app.world().get::<Layer>(middle), Some(&Layer::Retained));
    assert_eq!(app.world().get::<Layer>(first), Some(&Layer::Retained));
}

#[test]
fn retained_owner_prefers_the_active_transition() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let retained = app.world_mut().spawn(Stack::default()).id();
    let inactive = app
        .world_mut()
        .spawn((Stack::default(), Transition::from(retained)))
        .id();
    let active = app
        .world_mut()
        .spawn((Stack::default(), Active, Transition::from(retained)))
        .id();

    app.update();

    assert_eq!(app.world().get::<Layer>(active), Some(&Layer::Incoming));
    assert_eq!(app.world().get::<Layer>(inactive), Some(&Layer::Hidden));
    assert_eq!(app.world().get::<Layer>(retained), Some(&Layer::Retained));
}

#[test]
fn inactive_transition_does_not_own_a_retained_stack() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let retained = app.world_mut().spawn(Stack::default()).id();
    app.world_mut()
        .spawn((Stack::default(), Transition::from(retained)));

    app.update();

    assert_eq!(app.world().get::<Layer>(retained), Some(&Layer::Hidden));
}

#[test]
fn returning_to_a_retained_stack_cancels_the_transition() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let pane = app.world_mut().spawn(Pane).id();
    let first = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(pane)))
        .id();
    let second = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(pane)))
        .id();

    app.world_mut().write_message(FocusChanged {
        previous: ActiveStack {
            tab: None,
            pane: Some(pane),
            stack: Some(first),
        },
        current: ActiveStack {
            tab: None,
            pane: Some(pane),
            stack: Some(second),
        },
    });
    app.update();

    assert_eq!(
        app.world().get::<Transition>(second),
        Some(&Transition::from(first))
    );

    app.world_mut().write_message(FocusChanged {
        previous: ActiveStack {
            tab: None,
            pane: Some(pane),
            stack: Some(second),
        },
        current: ActiveStack {
            tab: None,
            pane: Some(pane),
            stack: Some(first),
        },
    });
    app.update();

    assert!(app.world().get::<Transition>(second).is_none());
}

#[test]
fn focus_between_panes_does_not_retain_the_previous_stack() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let first_pane = app.world_mut().spawn(Pane).id();
    let second_pane = app.world_mut().spawn(Pane).id();
    let first = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(first_pane)))
        .id();
    let second = app
        .world_mut()
        .spawn((Stack::default(), ChildOf(second_pane)))
        .id();

    app.world_mut().write_message(FocusChanged {
        previous: ActiveStack {
            tab: None,
            pane: Some(first_pane),
            stack: Some(first),
        },
        current: ActiveStack {
            tab: None,
            pane: Some(second_pane),
            stack: Some(second),
        },
    });
    app.update();

    assert!(app.world().get::<Transition>(second).is_none());
}

#[test]
fn focus_between_spaces_does_not_retain_the_previous_tab() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let first_space = app.world_mut().spawn(Space).id();
    let second_space = app.world_mut().spawn(Space).id();
    let first = app
        .world_mut()
        .spawn((Tab::default(), ChildOf(first_space)))
        .id();
    let second = app
        .world_mut()
        .spawn((Tab::default(), ChildOf(second_space)))
        .id();

    app.world_mut().write_message(FocusChanged {
        previous: ActiveStack {
            tab: Some(first),
            pane: None,
            stack: None,
        },
        current: ActiveStack {
            tab: Some(second),
            pane: None,
            stack: None,
        },
    });
    app.update();

    assert!(app.world().get::<Transition>(second).is_none());
}

#[test]
fn committing_a_nested_transition_retires_the_entire_chain() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let first = app.world_mut().spawn((Stack::default(), Retiring)).id();
    let second = app
        .world_mut()
        .spawn((
            Stack::default(),
            Retiring,
            retiring_transition(first, first, None),
        ))
        .id();
    let third = app
        .world_mut()
        .spawn((
            Stack::default(),
            Active,
            retiring_transition(second, second, None),
        ))
        .id();
    app.world_mut().spawn((
        Browser,
        PageReady {},
        PagePresented,
        SurfacePresentationReady,
        ChildOf(third),
    ));

    app.update();
    app.update();

    assert!(app.world().get_entity(first).is_err());
    assert!(app.world().get_entity(second).is_err());
    assert!(app.world().get_entity(third).is_ok());
}

#[test]
fn opening_stack_does_not_settle_from_its_ready_outgoing_surface() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PageSlotPlugin, PresentationPlugin));
    let outgoing = app.world_mut().spawn((Stack::default(), Retiring)).id();
    let incoming = app
        .world_mut()
        .spawn((
            StackBundle::default(),
            Active,
            retiring_transition(outgoing, outgoing, None),
            PageNavigation(PageOpenId::new()),
        ))
        .id();
    app.world_mut().spawn((
        Browser,
        PageReady {},
        PagePresented,
        SurfacePresentationReady,
        ChildOf(incoming),
    ));
    let navigation = app.world().get::<PageNavigation>(incoming).unwrap().0;
    app.world_mut().spawn((
        Browser,
        HostsPage,
        PageMetadata::default(),
        SurfaceHandoff::from((Vec::new(), navigation, 0, Duration::ZERO)),
        ChildOf(incoming),
    ));

    app.update();

    assert!(app.world().get_entity(outgoing).is_ok());
    assert!(app.world().get::<Transition>(incoming).is_some());
    assert!(app.world().get::<SlotTransition>(incoming).is_some());
}

#[test]
fn split_tab_waits_for_every_active_stack() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let outgoing = app.world_mut().spawn((Stack::default(), Retiring)).id();
    let incoming = app
        .world_mut()
        .spawn((
            TabBundle::default(),
            Active,
            retiring_transition(outgoing, outgoing, None),
        ))
        .id();
    let first_pane = app.world_mut().spawn(ChildOf(incoming)).id();
    let first_stack = app
        .world_mut()
        .spawn((Stack::default(), Active, ChildOf(first_pane)))
        .id();
    app.world_mut().spawn((
        Browser,
        PageReady {},
        PagePresented,
        SurfacePresentationReady,
        ChildOf(first_stack),
    ));
    let second_pane = app.world_mut().spawn(ChildOf(incoming)).id();
    let second_stack = app
        .world_mut()
        .spawn((Stack::default(), Active, ChildOf(second_pane)))
        .id();
    let second_surface = app
        .world_mut()
        .spawn((Browser, PageReady {}, ChildOf(second_stack)))
        .id();

    app.update();

    assert!(app.world().get_entity(outgoing).is_ok());
    assert!(app.world().get::<Transition>(incoming).is_some());

    app.world_mut()
        .entity_mut(second_surface)
        .insert((PagePresented, SurfacePresentationReady));
    app.update();

    assert!(app.world().get_entity(outgoing).is_ok());
    assert!(app.world().get::<Transition>(incoming).is_none());

    app.update();

    assert!(app.world().get_entity(outgoing).is_err());
    assert!(app.world().get::<Transition>(incoming).is_none());
}

#[test]
fn inactive_superseded_transition_cannot_retire_a_shared_outgoing_stack() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let outgoing = app.world_mut().spawn((Stack::default(), Retiring)).id();
    let superseded = app
        .world_mut()
        .spawn((
            Stack::default(),
            retiring_transition(outgoing, outgoing, None),
        ))
        .id();
    let current = app
        .world_mut()
        .spawn((Stack::default(), Active, Transition::from(outgoing)))
        .id();

    app.update();

    assert!(app.world().get::<Transition>(superseded).is_none());
    assert!(app.world().get_entity(outgoing).is_ok());

    app.world_mut().spawn((
        Browser,
        PageReady {},
        PagePresented,
        SurfacePresentationReady,
        ChildOf(current),
    ));
    for _ in 0..3 {
        app.update();
    }

    assert!(app.world().get_entity(outgoing).is_err());
}

#[test]
fn superseded_transition_transfers_retirement_and_tab_reset() {
    let mut app = App::new();
    app.add_plugins((core_plugins(), PresentationPlugin));
    let outgoing = app.world_mut().spawn(Stack::default()).id();
    let retired = app.world_mut().spawn(Stack::default()).id();
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "Worktree".into(),
                startup_dir: Some("/tmp/worktree".into()),
            },
            TabWorkspace {
                project_dir: "/tmp/worktree".into(),
            },
        ))
        .id();
    let superseded = app
        .world_mut()
        .spawn(with_reset_tab(
            retiring_transition(outgoing, retired, None),
            tab,
        ))
        .id();
    let current = app
        .world_mut()
        .spawn((Stack::default(), Active, Transition::from(outgoing)))
        .id();

    app.update();

    assert!(app.world().get::<Transition>(superseded).is_none());
    let transferred = app.world().get::<Transition>(current).unwrap();
    assert_eq!(transferred.retire, [retired]);
    assert_eq!(transferred.reset_tab, Some(tab));

    app.world_mut().spawn((
        Browser,
        PageReady {},
        PagePresented,
        SurfacePresentationReady,
        ChildOf(current),
    ));
    for _ in 0..3 {
        app.update();
    }

    assert!(app.world().get_entity(retired).is_err());
    assert_eq!(app.world().get::<Tab>(tab).unwrap().startup_dir, None);
    assert!(app.world().get::<TabWorkspace>(tab).is_none());
}
