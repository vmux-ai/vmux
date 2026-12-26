use super::*;
use bevy::prelude::{MessageReader, MinimalPlugins, ResMut, Resource, resource_exists};
use bevy::window::WindowResolution;

struct PlacementFixture {
    app: App,
    window: Entity,
    owner: Entity,
}

impl PlacementFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, LayoutPlacementPlugin))
            .insert_resource(NativeFixture {
                calls: Vec::new(),
                raises: Vec::new(),
                withheld: Vec::new(),
                raise_succeeds: true,
                hold: false,
                hold_raise: false,
                raise_host: None,
            })
            .add_systems(
                PostUpdate,
                (
                    match_fixture
                        .after(match_window)
                        .before(place)
                        .run_if(resource_exists::<NativeFixture>),
                    respond
                        .after(apply)
                        .before(confirm)
                        .run_if(resource_exists::<NativeFixture>),
                    respond_raise
                        .after(raise)
                        .before(finish)
                        .run_if(resource_exists::<NativeFixture>),
                ),
            );
        let window = app
            .world_mut()
            .spawn((
                Window {
                    resolution: WindowResolution::new(800, 600),
                    ..Default::default()
                },
                vmux_ecs::Active,
            ))
            .id();
        let owner = app
            .world_mut()
            .spawn((
                LayoutCef,
                WebviewWindowed,
                HostWindow(window),
                NativeReady(true),
                NativeHost(window),
            ))
            .id();
        Self { app, window, owner }
    }

    fn step(&mut self) -> Vec<(Entity, Entity, Vec2, f32, bool)> {
        self.app.update();
        let mut native = self.app.world_mut().resource_mut::<NativeFixture>();
        let mut calls = std::mem::take(&mut native.calls);
        let raises = std::mem::take(&mut native.raises);
        for call in &mut calls {
            call.4 = raises.contains(&call.0);
        }
        calls
    }

    fn ready(&mut self, ready: bool) {
        self.app
            .world_mut()
            .get_mut::<NativeReady>(self.owner)
            .unwrap()
            .0 = ready;
    }

    fn live_entities(&mut self) -> usize {
        let world = self.app.world_mut();
        let mut entities = world.query::<Entity>();
        entities.iter(world).count()
    }

    fn another_window(&mut self) -> Entity {
        self.app
            .world_mut()
            .spawn(Window {
                resolution: WindowResolution::new(800, 600),
                ..Default::default()
            })
            .id()
    }

    fn complete_frame(&mut self, attempt: Entity, ready: bool) {
        self.app
            .world_mut()
            .write_message(PlacementCompleted { attempt, ready });
    }
}

#[derive(Component)]
struct NativeReady(bool);

#[derive(Component)]
struct NativeHost(Entity);

#[derive(Resource)]
struct NativeFixture {
    calls: Vec<(Entity, Entity, Vec2, f32, bool)>,
    raises: Vec<Entity>,
    withheld: Vec<Entity>,
    raise_succeeds: bool,
    hold: bool,
    hold_raise: bool,
    raise_host: Option<Entity>,
}

fn match_fixture(
    mut requested: MessageReader<PlacementRequested>,
    attempts: Query<(&Placement, &ChildOf)>,
    views: Query<&NativeHost>,
    mut matched: MessageWriter<WindowMatched>,
) {
    for request in requested.read() {
        let Ok((target, parent)) = attempts.get(request.0) else {
            continue;
        };
        matched.write(WindowMatched {
            attempt: request.0,
            matched: views.get(parent.parent()).unwrap().0 == target.window,
        });
    }
}

fn respond(
    mut requested: MessageReader<FrameRequested>,
    attempts: Query<(&Placement, &ChildOf, Has<vmux_ecs::Active>)>,
    views: Query<(&NativeReady, &NativeHost)>,
    mut native: ResMut<NativeFixture>,
    mut completed: MessageWriter<PlacementCompleted>,
) {
    for request in requested.read() {
        let Ok((target, parent, active)) = attempts.get(request.0) else {
            continue;
        };
        let owner = parent.parent();
        let (view, native_host) = views.get(owner).unwrap();
        let ready = active && view.0;
        if active {
            native
                .calls
                .push((owner, native_host.0, target.size, target.scale, false));
        }
        if native.hold {
            native.withheld.push(request.0);
            continue;
        }
        completed.write(PlacementCompleted {
            attempt: request.0,
            ready,
        });
    }
}

fn respond_raise(
    mut requested: MessageReader<RaiseRequested>,
    attempts: Query<(&Placement, &ChildOf, Has<vmux_ecs::Active>)>,
    mut native: ResMut<NativeFixture>,
    mut views: Query<&mut NativeHost>,
    mut completed: MessageWriter<RaiseCompleted>,
) {
    for request in requested.read() {
        let Ok((target, parent, active)) = attempts.get(request.0) else {
            continue;
        };
        if let Some(host) = native.raise_host.take() {
            views.get_mut(parent.parent()).unwrap().0 = host;
        }
        let bound = active && views.get(parent.parent()).unwrap().0 == target.window;
        if bound {
            native.raises.push(parent.parent());
        }
        if native.hold_raise {
            native.withheld.push(request.0);
            continue;
        }
        completed.write(RaiseCompleted {
            attempt: request.0,
            raised: bound && native.raise_succeeds,
        });
    }
}

#[test]
fn native_adapter_absence_does_not_accumulate_work_and_recovery_drains_it() {
    let mut fixture = PlacementFixture::new();
    let native = fixture
        .app
        .world_mut()
        .remove_resource::<NativeFixture>()
        .unwrap();
    let baseline = fixture.live_entities();
    fixture.app.update();
    let pending = fixture.live_entities();
    for _ in 0..32 {
        fixture.app.update();
        assert_eq!(fixture.live_entities(), pending);
    }
    fixture.app.insert_resource(native);
    fixture.app.update();
    assert_eq!(fixture.live_entities(), baseline);
}

#[test]
fn native_adapter_absence_does_not_retain_retired_owner_or_window_work() {
    for retirement in 0..3 {
        let mut fixture = PlacementFixture::new();
        fixture
            .app
            .world_mut()
            .remove_resource::<NativeFixture>()
            .unwrap();
        let baseline = fixture.live_entities();
        fixture.app.update();
        match retirement {
            0 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.owner)
                    .remove::<LayoutCef>();
            }
            1 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.owner)
                    .remove::<WebviewWindowed>();
            }
            _ => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.window)
                    .remove::<Window>();
            }
        }
        fixture.app.update();
        assert_eq!(fixture.live_entities(), baseline);
    }
}

#[test]
fn stable_layouts_keep_frame_updates_without_repeating_a_successful_raise() {
    let mut fixture = PlacementFixture::new();
    assert_eq!(
        fixture.step(),
        [(
            fixture.owner,
            fixture.window,
            Vec2::new(800.0, 600.0),
            1.0,
            true
        )]
    );
    assert_eq!(
        fixture.step(),
        [(
            fixture.owner,
            fixture.window,
            Vec2::new(800.0, 600.0),
            1.0,
            false
        )]
    );
}

#[test]
fn a_view_that_becomes_ready_requests_its_first_raise() {
    let mut fixture = PlacementFixture::new();
    fixture.ready(false);
    assert!(!fixture.step()[0].4);
    fixture.ready(true);
    assert!(fixture.step()[0].4);
    assert!(!fixture.step()[0].4);
    fixture.ready(false);
    assert!(!fixture.step()[0].4);
    fixture.ready(true);
    assert!(fixture.step()[0].4);
}

#[test]
fn failed_raise_submission_does_not_suppress_the_next_attempt() {
    let mut fixture = PlacementFixture::new();
    fixture
        .app
        .world_mut()
        .resource_mut::<NativeFixture>()
        .raise_succeeds = false;
    assert!(fixture.step()[0].4);
    assert!(fixture.step()[0].4);
    fixture
        .app
        .world_mut()
        .resource_mut::<NativeFixture>()
        .raise_succeeds = true;
    assert!(fixture.step()[0].4);
    assert!(!fixture.step()[0].4);
}

#[test]
fn native_generation_replacement_cannot_reuse_a_raise_receipt() {
    let mut fixture = PlacementFixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(BinIpcSurfaceGeneration(1));
    fixture.step();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(BinIpcSurfaceGeneration(2));
    assert!(fixture.step()[0].4);
    assert!(!fixture.step()[0].4);
}

#[test]
fn a_native_window_change_before_raise_cannot_acknowledge_the_old_binding() {
    let mut fixture = PlacementFixture::new();
    let window = fixture.another_window();
    fixture
        .app
        .world_mut()
        .resource_mut::<NativeFixture>()
        .raise_host = Some(window);
    let calls = fixture.step();
    assert_eq!(calls.len(), 1);
    assert!(!calls[0].4);
    assert!(fixture.step().is_empty());
    fixture
        .app
        .world_mut()
        .get_mut::<NativeHost>(fixture.owner)
        .unwrap()
        .0 = fixture.window;
    assert!(fixture.step()[0].4);
    assert!(!fixture.step()[0].4);
}

#[test]
fn root_window_rebinding_waits_for_the_actual_native_binding() {
    let mut fixture = PlacementFixture::new();
    fixture.step();
    let window = fixture.another_window();
    fixture
        .app
        .world_mut()
        .get_mut::<HostWindow>(fixture.owner)
        .unwrap()
        .0 = window;
    assert!(fixture.step().is_empty());
    assert!(fixture.step().is_empty());
    fixture
        .app
        .world_mut()
        .get_mut::<NativeHost>(fixture.owner)
        .unwrap()
        .0 = window;
    assert_eq!(
        fixture.step(),
        [(fixture.owner, window, Vec2::new(800.0, 600.0), 1.0, true)]
    );
    assert!(!fixture.step()[0].4);
}

#[test]
fn changed_physical_dimensions_and_scale_refresh_native_placement() {
    let mut fixture = PlacementFixture::new();
    fixture.step();
    {
        let mut window = fixture
            .app
            .world_mut()
            .get_mut::<Window>(fixture.window)
            .unwrap();
        window.resolution = WindowResolution::new(1200, 900);
        window.resolution.set_scale_factor_override(Some(2.0));
    }
    assert_eq!(
        fixture.step(),
        [(
            fixture.owner,
            fixture.window,
            Vec2::new(1200.0, 900.0),
            2.0,
            true
        )]
    );
}

#[test]
fn layout_reattachment_cannot_reuse_the_previous_raise_receipt() {
    let mut fixture = PlacementFixture::new();
    fixture.step();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .remove::<LayoutCef>();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(LayoutCef);
    assert!(fixture.step()[0].4);
}

#[test]
fn windowed_view_reattachment_cannot_reuse_the_previous_raise_receipt() {
    let mut fixture = PlacementFixture::new();
    fixture.step();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .remove::<WebviewWindowed>();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(WebviewWindowed);
    assert!(fixture.step()[0].4);
}

#[test]
fn root_window_reattachment_reconciles_a_fresh_raise() {
    let mut fixture = PlacementFixture::new();
    fixture.step();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.window)
        .remove::<Window>();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.window)
        .insert(Window {
            resolution: WindowResolution::new(800, 600),
            ..Default::default()
        });
    assert!(fixture.step()[0].4);
}

#[test]
fn late_completion_cannot_acknowledge_a_reattached_layout() {
    let mut fixture = PlacementFixture::new();
    fixture
        .app
        .world_mut()
        .resource_mut::<NativeFixture>()
        .hold_raise = true;
    fixture.step();
    let old = fixture.app.world().resource::<NativeFixture>().withheld[0];
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .remove::<LayoutCef>();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(LayoutCef);
    {
        let mut native = fixture.app.world_mut().resource_mut::<NativeFixture>();
        native.hold_raise = false;
        native.raise_succeeds = false;
    }
    fixture.app.world_mut().write_message(RaiseCompleted {
        attempt: old,
        raised: true,
    });
    assert!(fixture.step()[0].4);
    fixture
        .app
        .world_mut()
        .resource_mut::<NativeFixture>()
        .raise_succeeds = true;
    assert!(fixture.step()[0].4);
    assert!(!fixture.step()[0].4);
}

#[test]
fn retired_native_completion_cannot_clear_a_replacement_window_receipt() {
    let mut fixture = PlacementFixture::new();
    fixture.app.world_mut().resource_mut::<NativeFixture>().hold = true;
    fixture.step();
    let old = fixture.app.world().resource::<NativeFixture>().withheld[0];
    let window = fixture.another_window();
    fixture
        .app
        .world_mut()
        .get_mut::<HostWindow>(fixture.owner)
        .unwrap()
        .0 = window;
    fixture
        .app
        .world_mut()
        .get_mut::<NativeHost>(fixture.owner)
        .unwrap()
        .0 = window;
    fixture.app.world_mut().resource_mut::<NativeFixture>().hold = false;
    assert!(fixture.step()[0].4);
    fixture.complete_frame(old, false);
    assert!(!fixture.step()[0].4);
    assert!(!fixture.step()[0].4);
}

#[test]
fn a_missing_window_does_not_receive_native_placement() {
    let mut fixture = PlacementFixture::new();
    fixture.step();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.window)
        .remove::<Window>();
    assert!(fixture.step().is_empty());
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.window)
        .insert(Window {
            resolution: WindowResolution::new(800, 600),
            ..Default::default()
        });
    assert!(fixture.step()[0].4);
}

#[test]
fn independent_layouts_do_not_share_raise_suppression() {
    let mut fixture = PlacementFixture::new();
    let window = fixture.another_window();
    let other = fixture
        .app
        .world_mut()
        .spawn((
            LayoutCef,
            WebviewWindowed,
            HostWindow(window),
            NativeReady(true),
            NativeHost(window),
        ))
        .id();
    assert_eq!(fixture.step().iter().filter(|call| call.4).count(), 2);
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .remove::<LayoutCef>();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(LayoutCef);
    let calls = fixture.step();
    assert!(calls.iter().any(|call| call.0 == fixture.owner && call.4));
    assert!(calls.iter().any(|call| call.0 == other && !call.4));
}
