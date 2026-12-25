use super::*;
use bevy::ecs::message::MessageCursor;
use bevy::prelude::{Messages, MinimalPlugins, ResMut};
use bevy_cef::prelude::HostWindow;

struct ViewportFixture {
    app: App,
    wakes: MessageCursor<WakeRequested>,
    window: Entity,
    owner: Entity,
}

impl ViewportFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, ViewportPlugin))
            .insert_resource(NativeFixture {
                calls: Vec::new(),
                withheld: Vec::new(),
                submitted: true,
                hold: false,
            })
            .add_systems(
                PostUpdate,
                (
                    observe_fixture.after(observe).before(request),
                    respond.after(apply).before(confirm),
                ),
            );
        let window = app
            .world_mut()
            .spawn((Window::default(), vmux_ecs::Active))
            .id();
        let owner = app
            .world_mut()
            .spawn((
                Browser,
                WebviewSize(Vec2::new(640.0, 480.0)),
                HostWindow(window),
                vmux_layout::window::WindowHost(window),
                NativeReady(true),
            ))
            .id();
        Self {
            app,
            wakes: MessageCursor::default(),
            window,
            owner,
        }
    }

    fn step(&mut self) -> (Vec<(Entity, Vec2, f32)>, bool) {
        self.app.update();
        let calls = match self.app.world_mut().get_resource_mut::<NativeFixture>() {
            Some(mut native) => std::mem::take(&mut native.calls),
            None => Vec::new(),
        };
        let wake = self
            .wakes
            .read(self.app.world().resource::<Messages<WakeRequested>>())
            .count()
            > 0;
        (calls, wake)
    }

    fn ready(&mut self, ready: bool) {
        self.app
            .world_mut()
            .get_mut::<NativeReady>(self.owner)
            .unwrap()
            .0 = ready;
    }

    fn scale(&mut self, scale: f32) {
        self.app
            .world_mut()
            .get_mut::<Window>(self.window)
            .unwrap()
            .resolution
            .set_scale_factor_override(Some(scale));
    }

    fn live_entities(&mut self) -> usize {
        let world = self.app.world_mut();
        world.query::<Entity>().iter(world).count()
    }

    fn complete(&mut self, attempt: Entity, submitted: bool) {
        self.app
            .world_mut()
            .write_message(ResizeCompleted { attempt, submitted });
    }
}

#[derive(Component)]
struct NativeReady(bool);

#[derive(bevy::prelude::Resource)]
struct NativeFixture {
    calls: Vec<(Entity, Vec2, f32)>,
    withheld: Vec<Entity>,
    submitted: bool,
    hold: bool,
}

fn observe_fixture(
    native: Option<Res<NativeFixture>>,
    mut owners: Query<(&NativeReady, &mut Available)>,
) {
    if native.is_none() {
        return;
    }
    for (native, mut available) in &mut owners {
        if available.0 != native.0 {
            available.0 = native.0;
        }
    }
}

fn respond(
    mut requested: MessageReader<ResizeRequested>,
    attempts: Query<(&Resize, &ChildOf, Has<vmux_ecs::Active>)>,
    native: Option<ResMut<NativeFixture>>,
    mut completed: MessageWriter<ResizeCompleted>,
) {
    let Some(mut native) = native else {
        return;
    };
    for request in requested.read() {
        let Ok((target, parent, active)) = attempts.get(request.0) else {
            continue;
        };
        if active {
            native
                .calls
                .push((parent.parent(), target.size, target.scale));
        }
        if native.hold {
            native.withheld.push(request.0);
            continue;
        }
        completed.write(ResizeCompleted {
            attempt: request.0,
            submitted: active && native.submitted,
        });
    }
}

#[test]
fn stable_native_sizes_do_not_repeat_resize_or_wake() {
    let mut fixture = ViewportFixture::new();
    let (calls, wake) = fixture.step();
    assert_eq!(calls, [(fixture.owner, Vec2::new(640.0, 480.0), 1.0)]);
    assert!(wake);
    assert_eq!(fixture.step(), (Vec::new(), false));
}

#[test]
fn missing_native_browsers_wake_once_and_resize_when_created() {
    let mut fixture = ViewportFixture::new();
    fixture.ready(false);
    assert_eq!(fixture.step(), (Vec::new(), true));
    assert_eq!(fixture.step(), (Vec::new(), false));
    fixture.ready(true);
    assert_eq!(fixture.step().0.len(), 1);
    assert_eq!(fixture.step(), (Vec::new(), false));
    fixture.ready(false);
    assert_eq!(fixture.step(), (Vec::new(), true));
    fixture.ready(true);
    assert_eq!(fixture.step().0.len(), 1);
}

#[test]
fn unavailable_submission_is_retried_without_acknowledging_success() {
    let mut fixture = ViewportFixture::new();
    fixture
        .app
        .world_mut()
        .resource_mut::<NativeFixture>()
        .submitted = false;
    assert_eq!(fixture.step().0.len(), 1);
    assert_eq!(fixture.step().0.len(), 1);
    fixture
        .app
        .world_mut()
        .resource_mut::<NativeFixture>()
        .submitted = true;
    assert_eq!(fixture.step().0.len(), 1);
    assert_eq!(fixture.step(), (Vec::new(), false));
}

#[test]
fn resize_uses_current_dimensions_and_host_scale() {
    let mut fixture = ViewportFixture::new();
    fixture.step();
    fixture
        .app
        .world_mut()
        .get_mut::<WebviewSize>(fixture.owner)
        .unwrap()
        .0 = Vec2::new(800.0, 600.0);
    fixture.scale(2.0);
    assert_eq!(
        fixture.step().0,
        [(fixture.owner, Vec2::new(800.0, 600.0), 2.0)]
    );
}

#[test]
fn scale_noise_below_the_native_tolerance_does_not_resize() {
    let mut fixture = ViewportFixture::new();
    fixture.scale(2.0);
    fixture.step();
    fixture.scale(2.005);
    assert_eq!(fixture.step(), (Vec::new(), false));
    fixture.scale(2.02);
    assert_eq!(fixture.step().0.len(), 1);
}

#[test]
fn moving_to_another_host_resizes_even_with_identical_geometry() {
    let mut fixture = ViewportFixture::new();
    fixture.step();
    let window = fixture.app.world_mut().spawn(Window::default()).id();
    fixture
        .app
        .world_mut()
        .get_mut::<HostWindow>(fixture.owner)
        .unwrap()
        .0 = window;
    fixture
        .app
        .world_mut()
        .get_mut::<vmux_layout::window::WindowHost>(fixture.owner)
        .unwrap()
        .0 = window;
    assert_eq!(fixture.step().0.len(), 1);
    assert_eq!(fixture.step(), (Vec::new(), false));
}

#[test]
fn focused_window_fallback_rebinds_with_its_host() {
    let mut fixture = ViewportFixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .remove::<(HostWindow, vmux_layout::window::WindowHost)>();
    fixture.step();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.window)
        .remove::<vmux_ecs::Active>();
    fixture
        .app
        .world_mut()
        .spawn((Window::default(), vmux_ecs::Active));
    assert_eq!(fixture.step().0.len(), 1);
}

#[test]
fn window_resize_refreshes_all_current_browser_sizes() {
    let mut fixture = ViewportFixture::new();
    let other = fixture
        .app
        .world_mut()
        .spawn((
            Browser,
            WebviewSize(Vec2::new(320.0, 240.0)),
            HostWindow(fixture.window),
            vmux_layout::window::WindowHost(fixture.window),
            NativeReady(true),
        ))
        .id();
    assert_eq!(fixture.step().0.len(), 2);
    assert_eq!(fixture.step(), (Vec::new(), false));
    fixture.app.world_mut().write_message(WindowResized {
        window: fixture.window,
        width: 1200.0,
        height: 900.0,
    });
    let mut owners: Vec<_> = fixture.step().0.into_iter().map(|call| call.0).collect();
    owners.sort();
    let mut expected = vec![fixture.owner, other];
    expected.sort();
    assert_eq!(owners, expected);
}

#[test]
fn browser_reattachment_replays_identical_native_size() {
    let mut fixture = ViewportFixture::new();
    fixture.step();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .remove::<Browser>();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(Browser);
    assert_eq!(fixture.step().0.len(), 1);
}

#[test]
fn size_reattachment_replays_identical_native_size() {
    let mut fixture = ViewportFixture::new();
    fixture.step();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .remove::<WebviewSize>();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(WebviewSize(Vec2::new(640.0, 480.0)));
    assert_eq!(fixture.step().0.len(), 1);
}

#[test]
fn late_completion_cannot_acknowledge_a_reattached_browser() {
    let mut fixture = ViewportFixture::new();
    fixture.app.world_mut().resource_mut::<NativeFixture>().hold = true;
    fixture.step();
    let old = fixture.app.world().resource::<NativeFixture>().withheld[0];
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .remove::<Browser>();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(Browser);
    {
        let mut native = fixture.app.world_mut().resource_mut::<NativeFixture>();
        native.hold = false;
        native.submitted = false;
    }
    fixture.complete(old, true);
    assert_eq!(fixture.step().0.len(), 1);
    fixture
        .app
        .world_mut()
        .resource_mut::<NativeFixture>()
        .submitted = true;
    assert_eq!(fixture.step().0.len(), 1);
    assert_eq!(fixture.step(), (Vec::new(), false));
}

#[test]
fn completion_for_old_dimensions_cannot_suppress_current_resize() {
    let mut fixture = ViewportFixture::new();
    fixture.app.world_mut().resource_mut::<NativeFixture>().hold = true;
    fixture.step();
    let old = fixture.app.world().resource::<NativeFixture>().withheld[0];
    fixture
        .app
        .world_mut()
        .get_mut::<WebviewSize>(fixture.owner)
        .unwrap()
        .0 = Vec2::new(800.0, 600.0);
    {
        let mut native = fixture.app.world_mut().resource_mut::<NativeFixture>();
        native.hold = false;
        native.submitted = false;
    }
    fixture.complete(old, true);
    assert_eq!(
        fixture.step().0,
        [(fixture.owner, Vec2::new(800.0, 600.0), 1.0)]
    );
    fixture
        .app
        .world_mut()
        .resource_mut::<NativeFixture>()
        .submitted = true;
    assert_eq!(fixture.step().0.len(), 1);
}

#[test]
fn overlays_leave_resize_ownership_and_return_with_fresh_history() {
    let mut fixture = ViewportFixture::new();
    fixture.step();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .insert(WindowOverlay);
    assert_eq!(fixture.step(), (Vec::new(), false));
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.owner)
        .remove::<WindowOverlay>();
    assert_eq!(fixture.step().0.len(), 1);
}

#[test]
fn retired_owner_completions_do_not_resize_a_replacement_entity() {
    let mut fixture = ViewportFixture::new();
    fixture.app.world_mut().resource_mut::<NativeFixture>().hold = true;
    fixture.step();
    let old = fixture.app.world().resource::<NativeFixture>().withheld[0];
    fixture.app.world_mut().entity_mut(fixture.owner).despawn();
    let replacement = fixture
        .app
        .world_mut()
        .spawn((
            Browser,
            WebviewSize(Vec2::new(320.0, 240.0)),
            NativeReady(true),
        ))
        .id();
    fixture.app.world_mut().resource_mut::<NativeFixture>().hold = false;
    fixture.complete(old, true);
    assert_eq!(
        fixture.step().0,
        [(replacement, Vec2::new(320.0, 240.0), 1.0)]
    );
}

#[test]
fn adapter_loss_replays_unchanged_geometry_after_recovery() {
    let mut fixture = ViewportFixture::new();
    assert_eq!(fixture.step().0.len(), 1);
    let count = fixture.live_entities();
    let native = fixture
        .app
        .world_mut()
        .remove_resource::<NativeFixture>()
        .unwrap();
    assert_eq!(fixture.step(), (Vec::new(), true));
    assert_eq!(fixture.step(), (Vec::new(), false));
    assert_eq!(fixture.live_entities(), count);
    fixture.app.insert_resource(native);
    assert_eq!(
        fixture.step().0,
        [(fixture.owner, Vec2::new(640.0, 480.0), 1.0)]
    );
    assert_eq!(fixture.step(), (Vec::new(), false));
    assert_eq!(fixture.live_entities(), count);
}

#[test]
fn absent_adapter_does_not_accumulate_obsolete_resize_work() {
    let mut fixture = ViewportFixture::new();
    assert_eq!(fixture.step().0.len(), 1);
    let count = fixture.live_entities();
    fixture.app.world_mut().resource_mut::<NativeFixture>().hold = true;
    fixture.scale(2.0);
    fixture.step();
    let mut native = fixture
        .app
        .world_mut()
        .remove_resource::<NativeFixture>()
        .unwrap();
    let old = native.withheld[0];
    for index in 0..64 {
        fixture
            .app
            .world_mut()
            .get_mut::<WebviewSize>(fixture.owner)
            .unwrap()
            .0 = Vec2::new(800.0 + index as f32, 600.0);
        fixture.app.world_mut().write_message(WindowResized {
            window: fixture.window,
            width: 1200.0,
            height: 900.0,
        });
        assert!(fixture.step().0.is_empty());
        assert_eq!(fixture.live_entities(), count);
    }
    native.hold = false;
    fixture.app.insert_resource(native);
    fixture.complete(old, true);
    assert_eq!(
        fixture.step().0,
        [(fixture.owner, Vec2::new(863.0, 600.0), 2.0)]
    );
    assert_eq!(fixture.step(), (Vec::new(), false));
    assert_eq!(fixture.live_entities(), count);
}

#[test]
fn superseded_resize_work_stays_bounded_without_completions() {
    let mut fixture = ViewportFixture::new();
    assert_eq!(fixture.step().0.len(), 1);
    let alternate = fixture.app.world_mut().spawn(Window::default()).id();
    let count = fixture.live_entities();
    fixture.app.world_mut().resource_mut::<NativeFixture>().hold = true;
    for index in 0..64 {
        fixture
            .app
            .world_mut()
            .get_mut::<WebviewSize>(fixture.owner)
            .unwrap()
            .0 = Vec2::new(800.0 + index as f32, 600.0);
        fixture
            .app
            .world_mut()
            .get_mut::<HostWindow>(fixture.owner)
            .unwrap()
            .0 = if index % 2 == 0 {
            fixture.window
        } else {
            alternate
        };
        if index % 3 == 0 {
            fixture.app.world_mut().write_message(WindowResized {
                window: fixture.window,
                width: 1200.0,
                height: 900.0,
            });
        }
        assert_eq!(fixture.step().0.len(), 1);
        assert_eq!(fixture.live_entities(), count + 1);
    }
    let withheld = std::mem::take(
        &mut fixture
            .app
            .world_mut()
            .resource_mut::<NativeFixture>()
            .withheld,
    );
    fixture.app.world_mut().resource_mut::<NativeFixture>().hold = false;
    for attempt in withheld {
        fixture.complete(attempt, true);
    }
    assert_eq!(fixture.step(), (Vec::new(), true));
    assert_eq!(fixture.step(), (Vec::new(), false));
    assert_eq!(fixture.live_entities(), count);
}

#[test]
fn owner_retirement_releases_resize_work_without_completion() {
    for transition in 0..3 {
        let mut fixture = ViewportFixture::new();
        fixture.step();
        let count = fixture.live_entities();
        fixture.app.world_mut().resource_mut::<NativeFixture>().hold = true;
        fixture.scale(2.0);
        fixture.step();
        assert_eq!(fixture.live_entities(), count + 1);
        let old = fixture.app.world().resource::<NativeFixture>().withheld[0];
        match transition {
            0 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.owner)
                    .remove::<Browser>();
            }
            1 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.owner)
                    .remove::<WebviewSize>();
            }
            _ => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.owner)
                    .insert(WindowOverlay);
            }
        }
        assert_eq!(fixture.step(), (Vec::new(), false));
        assert_eq!(fixture.live_entities(), count);
        fixture.complete(old, true);
        assert_eq!(fixture.step(), (Vec::new(), false));
        fixture.app.world_mut().resource_mut::<NativeFixture>().hold = false;
        match transition {
            0 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.owner)
                    .insert(Browser);
            }
            1 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.owner)
                    .insert(WebviewSize(Vec2::new(640.0, 480.0)));
            }
            _ => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.owner)
                    .remove::<WindowOverlay>();
            }
        }
        assert_eq!(fixture.step().0.len(), 1);
        assert_eq!(fixture.step(), (Vec::new(), false));
        assert_eq!(fixture.live_entities(), count);
    }
}
