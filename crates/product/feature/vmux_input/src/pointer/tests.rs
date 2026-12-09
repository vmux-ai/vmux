use super::*;
use bevy_cef::core::prelude::NativeMouseButtons;

struct PointerFixture {
    app: App,
    first: Entity,
    second: Entity,
}

impl PointerFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::input::InputPlugin, PointerPlugin))
            .add_message::<CursorMoved>()
            .add_message::<WindowFocused>();
        let first = app.world_mut().spawn(Window::default()).id();
        let second = app.world_mut().spawn(Window::default()).id();
        app.update();
        Self { app, first, second }
    }

    fn send(&mut self, input: PointerInput) {
        self.app.world_mut().write_message(input);
    }
}

#[test]
fn pointer_ingress_retains_window_identity_and_button_motion_order() {
    let mut fixture = PointerFixture::new();
    for input in [
        PointerInput::sample(
            fixture.first,
            Vec2::new(10.0, 20.0),
            NativeMouseButtons::default(),
            true,
        ),
        PointerInput::buttons(
            fixture.first,
            NativeMouseButtons {
                left: true,
                ..default()
            },
        ),
        PointerInput::sample(
            fixture.second,
            Vec2::new(30.0, 40.0),
            NativeMouseButtons::default(),
            true,
        ),
        PointerInput::buttons(fixture.first, NativeMouseButtons::default()),
    ] {
        fixture.send(input);
    }
    fixture.app.update();
    let first = fixture
        .app
        .world()
        .get::<PointerState>(fixture.first)
        .unwrap();
    assert_eq!(first.position_px, Some(Vec2::new(10.0, 20.0)));
    assert_eq!(first.motion_sequence, 1);
    assert_eq!(first.sequence, 3);
    assert!(!first.buttons.left);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<PointerState>(fixture.second)
            .unwrap()
            .position_px,
        Some(Vec2::new(30.0, 40.0))
    );
    let updates = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<PointerUpdated>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(updates.len(), 4);
    assert!(!updates[0].buttons.left);
    assert!(updates[1].buttons.left);
    assert!(updates[3].previous_buttons.left);
    assert!(!updates[3].buttons.left);
}

#[test]
fn pointer_ingress_rejects_removed_origins_and_nonfinite_samples() {
    let mut fixture = PointerFixture::new();
    let stale = fixture.first;
    fixture.app.world_mut().despawn(stale);
    let replacement = fixture.app.world_mut().spawn(Window::default()).id();
    fixture.send(PointerInput::sample(
        stale,
        Vec2::ONE,
        NativeMouseButtons {
            left: true,
            ..default()
        },
        true,
    ));
    fixture.send(PointerInput::sample(
        fixture.second,
        Vec2::splat(f32::NAN),
        NativeMouseButtons::default(),
        true,
    ));
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<PointerState>(replacement)
            .unwrap()
            .sequence,
        0
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<PointerState>(fixture.second)
            .unwrap()
            .sequence,
        0
    );
}

#[test]
fn pointer_focus_loss_preserves_release_position_and_clears_capture() {
    let mut fixture = PointerFixture::new();
    let owner = fixture.app.world_mut().spawn_empty().id();
    fixture.send(PointerInput::sample(
        fixture.first,
        Vec2::new(30.0, 40.0),
        NativeMouseButtons {
            left: true,
            ..default()
        },
        true,
    ));
    fixture.app.update();
    PointerCaptureMut(
        &mut fixture
            .app
            .world_mut()
            .get_mut::<PointerCapture>(fixture.first)
            .unwrap(),
    )
    .claim(owner, MouseButton::Left);
    fixture.send(PointerInput::cancel(fixture.first));
    fixture.app.update();
    assert_eq!(
        PointerCaptureRef(
            fixture
                .app
                .world()
                .get::<PointerCapture>(fixture.first)
                .unwrap()
        )
        .owner(),
        None
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<PointerState>(fixture.first)
            .unwrap()
            .position_px,
        None
    );
    let events = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<PointerUpdated>>()
        .drain()
        .collect::<Vec<_>>();
    let release = events.last().unwrap();
    assert_eq!(release.position_px, Some(Vec2::new(30.0, 40.0)));
    assert_eq!(release.capture_owner, Some(owner));
    assert!(release.cancelled && release.previous_buttons.left && !release.buttons.left);
}

#[test]
fn pointer_owner_despawn_releases_capture_without_an_input_event() {
    let mut fixture = PointerFixture::new();
    let owner = fixture.app.world_mut().spawn_empty().id();
    PointerCaptureMut(
        &mut fixture
            .app
            .world_mut()
            .get_mut::<PointerCapture>(fixture.second)
            .unwrap(),
    )
    .claim(owner, MouseButton::Left);
    fixture.app.world_mut().despawn(owner);
    fixture.app.update();
    assert_eq!(
        PointerCaptureRef(
            fixture
                .app
                .world()
                .get::<PointerCapture>(fixture.second)
                .unwrap()
        )
        .owner(),
        None
    );
}

#[test]
fn pointer_mailbox_overflow_cancels_ownership_and_keeps_the_final_release() {
    let mut fixture = PointerFixture::new();
    fixture.send(PointerInput::sample(
        fixture.first,
        Vec2::ONE,
        NativeMouseButtons {
            left: true,
            ..default()
        },
        true,
    ));
    fixture.app.update();
    let inbox = fixture.app.world().resource::<PointerInbox>().clone();
    for _ in 0..PointerInboxHandle::CAPACITY {
        PointerInboxHandle(&inbox).send(PointerInput::buttons(
            fixture.first,
            NativeMouseButtons {
                left: true,
                ..default()
            },
        ));
    }
    PointerInboxHandle(&inbox).send(PointerInput::buttons(
        fixture.first,
        NativeMouseButtons::default(),
    ));
    fixture.app.update();
    assert!(
        !fixture
            .app
            .world()
            .get::<PointerState>(fixture.first)
            .unwrap()
            .buttons
            .left
    );
    let events = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<PointerUpdated>>()
        .drain()
        .collect::<Vec<_>>();
    assert!(
        events
            .iter()
            .any(|event| event.window == fixture.first && event.cancelled)
    );
    assert!(!events.last().unwrap().buttons.left);
}
