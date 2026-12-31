use super::*;
use bevy_math::prelude::*;

struct PointerFixture {
    app: App,
    first: Entity,
    second: Entity,
}

impl PointerFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            bevy_input::InputPlugin,
            PointerPlugin,
        ))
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
        PointerInput::from((
            fixture.first,
            Vec2::new(10.0, 20.0),
            PointerButtons::default(),
            true,
        )),
        PointerInput::from((
            fixture.first,
            PointerButtons {
                left: true,
                ..Default::default()
            },
        )),
        PointerInput::from((
            fixture.second,
            Vec2::new(30.0, 40.0),
            PointerButtons::default(),
            true,
        )),
        PointerInput::from((fixture.first, PointerButtons::default())),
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
    fixture.send(PointerInput::from((
        stale,
        Vec2::ONE,
        PointerButtons {
            left: true,
            ..Default::default()
        },
        true,
    )));
    fixture.send(PointerInput::from((
        fixture.second,
        Vec2::splat(f32::NAN),
        PointerButtons::default(),
        true,
    )));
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
    fixture.send(PointerInput::from((
        fixture.first,
        Vec2::new(30.0, 40.0),
        PointerButtons {
            left: true,
            ..Default::default()
        },
        true,
    )));
    fixture.app.update();
    let mut capture = fixture
        .app
        .world_mut()
        .get_mut::<PointerCapture>(fixture.first)
        .unwrap();
    capture.claim = (capture.claim, owner, MouseButton::Left).into();
    fixture.send(PointerInput::from(fixture.first));
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<PointerCapture>(fixture.first)
            .unwrap()
            .claim
            .owner,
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
    let mut capture = fixture
        .app
        .world_mut()
        .get_mut::<PointerCapture>(fixture.second)
        .unwrap();
    capture.claim = (capture.claim, owner, MouseButton::Left).into();
    fixture.app.world_mut().despawn(owner);
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<PointerCapture>(fixture.second)
            .unwrap()
            .claim
            .owner,
        None
    );
}

#[test]
fn pointer_mailbox_overflow_cancels_ownership_and_keeps_the_final_release() {
    let mut fixture = PointerFixture::new();
    fixture.send(PointerInput::from((
        fixture.first,
        Vec2::ONE,
        PointerButtons {
            left: true,
            ..Default::default()
        },
        true,
    )));
    fixture.app.update();
    let inbox = fixture
        .app
        .world_mut()
        .query::<&PointerInbox>()
        .single(fixture.app.world())
        .unwrap()
        .clone();
    for _ in 0..super::inbox::POINTER_INBOX_CAPACITY {
        let _ = PointerMailboxUpdate::from((
            &inbox.0,
            PointerInput::from((
                fixture.first,
                PointerButtons {
                    left: true,
                    ..Default::default()
                },
            )),
        ));
    }
    let _ = PointerMailboxUpdate::from((
        &inbox.0,
        PointerInput::from((fixture.first, PointerButtons::default())),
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
