use super::*;
use crate::NavigationRequest;
use bevy::prelude::{App, MessageReader, MessageWriter, Plugin};
use vmux_ecs::PageMetadata;

struct HistoryFixturePlugin;

impl Plugin for HistoryFixturePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((vmux_input::WheelPlugin, NativeHistoryPlugin))
            .add_message::<Claim>()
            .add_message::<Invalidate>()
            .add_message::<NavigationRequest>()
            .add_systems(
                Update,
                (invalidate, claim).chain().in_set(DomainSet::Domain),
            );
    }
}

#[derive(Message)]
struct Claim {
    surface: Entity,
    operation: NavigationOperation,
    at: Instant,
}

#[derive(Message)]
struct Invalidate {
    surface: Entity,
    at: Instant,
}

fn claim(
    mut requests: MessageReader<Claim>,
    mut history: HistoryClaims,
    mut navigations: MessageWriter<NavigationRequest>,
) {
    for request in requests.read() {
        if history.claim(request.surface, request.operation, request.at) {
            navigations.write(NavigationRequest::surface(
                request.surface,
                request.operation,
            ));
        }
    }
}

fn invalidate(mut requests: MessageReader<Invalidate>, mut history: HistoryClaims) {
    for request in requests.read() {
        history.invalidate(request.surface, request.at);
    }
}

struct HistoryFixture {
    app: App,
    window: Entity,
    surface: Entity,
    requests: bevy::ecs::message::MessageCursor<NavigationRequest>,
}

impl HistoryFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, HistoryFixturePlugin));
        let window = app.world_mut().spawn(Window::default()).id();
        let stack = app
            .world_mut()
            .spawn((
                bevy_cef::prelude::HostWindow(window),
                vmux_layout::window::WindowHost(window),
            ))
            .id();
        let surface = app
            .world_mut()
            .spawn((
                vmux_layout::Browser,
                PaneFrame {
                    left: 10.0,
                    top: 20.0,
                    width: 200.0,
                    height: 100.0,
                },
                ChildOf(stack),
            ))
            .id();
        app.world_mut()
            .entity_mut(stack)
            .insert(vmux_layout::page_slot::Current::new(
                Some(surface),
                PageMetadata::default(),
            ));
        app.update();
        Self {
            app,
            window,
            surface,
            requests: Default::default(),
        }
    }

    fn wheel(&mut self, phase: WheelPhase, delta: Vec2, at: Instant) {
        self.app.world_mut().write_message(NativeWheelInput {
            window: Some(self.window),
            position: Vec2::new(50.0, 50.0),
            delta,
            phase,
            at,
            has_native_event: true,
            precise: true,
            modifiers: Default::default(),
        });
    }

    fn invalidate(&mut self, at: Instant) {
        self.app.world_mut().write_message(Invalidate {
            surface: self.surface,
            at,
        });
    }

    fn claim(&mut self, operation: NavigationOperation, at: Instant) -> Vec<NavigationRequest> {
        self.claim_surface(self.surface, operation, at)
    }

    fn claim_surface(
        &mut self,
        surface: Entity,
        operation: NavigationOperation,
        at: Instant,
    ) -> Vec<NavigationRequest> {
        self.app.world_mut().write_message(Claim {
            surface,
            operation,
            at,
        });
        self.app.update();
        self.requests
            .read(self.app.world().resource::<Messages<NavigationRequest>>())
            .copied()
            .collect()
    }
}

#[test]
fn axis_noise_preserves_one_horizontal_navigation_claim() {
    let mut fixture = HistoryFixture::new();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(0.0, 3.0), at);
    fixture.wheel(
        WheelPhase::Changed,
        Vec2::new(-120.0, 1.0),
        at + Duration::from_millis(16),
    );
    fixture.wheel(
        WheelPhase::Changed,
        Vec2::new(-120.0, 1.0),
        at + Duration::from_millis(32),
    );
    assert_eq!(
        fixture.claim(NavigationOperation::Back, at + Duration::from_millis(33)),
        vec![NavigationRequest::surface(
            fixture.surface,
            NavigationOperation::Back
        )]
    );
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(34))
            .is_empty()
    );
}

#[test]
fn short_scrolls_and_wrong_direction_do_not_authorize_history() {
    let mut fixture = HistoryFixture::new();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(-32.0, 0.0), at);
    fixture.wheel(
        WheelPhase::Changed,
        Vec2::new(-167.0, 0.0),
        at + Duration::from_millis(16),
    );
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(17))
            .is_empty()
    );
    fixture.wheel(
        WheelPhase::Changed,
        Vec2::new(-1.0, 0.0),
        at + Duration::from_millis(32),
    );
    assert!(
        fixture
            .claim(NavigationOperation::Forward, at + Duration::from_millis(33))
            .is_empty()
    );
    assert_eq!(
        fixture.claim(NavigationOperation::Back, at + Duration::from_millis(34)),
        vec![NavigationRequest::surface(
            fixture.surface,
            NavigationOperation::Back
        )]
    );
}

#[test]
fn late_document_invalidation_cancels_only_gestures_started_before_it() {
    let mut fixture = HistoryFixture::new();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), at);
    fixture.wheel(
        WheelPhase::Changed,
        Vec2::new(-1.0, 0.0),
        at + Duration::from_millis(32),
    );
    fixture.invalidate(at + Duration::from_millis(16));
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(33))
            .is_empty()
    );
    fixture.wheel(
        WheelPhase::Changed,
        Vec2::new(-240.0, 0.0),
        at + Duration::from_millis(48),
    );
    fixture.wheel(
        WheelPhase::Momentum,
        Vec2::new(-240.0, 0.0),
        at + Duration::from_millis(64),
    );
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(65))
            .is_empty()
    );
    fixture.wheel(
        WheelPhase::Begin,
        Vec2::new(-240.0, 0.0),
        at + Duration::from_millis(80),
    );
    fixture.invalidate(at + Duration::from_millis(72));
    assert_eq!(
        fixture.claim(NavigationOperation::Back, at + Duration::from_millis(81)),
        vec![NavigationRequest::surface(
            fixture.surface,
            NavigationOperation::Back
        )]
    );
}

#[test]
fn interleaved_windows_have_independent_gestures_and_cancellation() {
    let mut fixture = HistoryFixture::new();
    let second_window = fixture.app.world_mut().spawn(Window::default()).id();
    let second_stack = fixture
        .app
        .world_mut()
        .spawn((
            bevy_cef::prelude::HostWindow(second_window),
            vmux_layout::window::WindowHost(second_window),
        ))
        .id();
    let second_surface = fixture
        .app
        .world_mut()
        .spawn((
            vmux_layout::Browser,
            PaneFrame {
                left: 10.0,
                top: 20.0,
                width: 200.0,
                height: 100.0,
            },
            ChildOf(second_stack),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(second_stack)
        .insert(vmux_layout::page_slot::Current::new(
            Some(second_surface),
            PageMetadata::default(),
        ));
    fixture.app.update();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), at);
    fixture.app.world_mut().write_message(NativeWheelInput {
        window: Some(second_window),
        position: Vec2::new(50.0, 50.0),
        delta: Vec2::new(240.0, 0.0),
        phase: WheelPhase::Begin,
        at,
        has_native_event: true,
        precise: true,
        modifiers: Default::default(),
    });
    fixture.wheel(
        WheelPhase::Cancel,
        Vec2::ZERO,
        at + Duration::from_millis(1),
    );
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(2))
            .is_empty()
    );
    assert_eq!(
        fixture.claim_surface(
            second_surface,
            NavigationOperation::Forward,
            at + Duration::from_millis(2)
        ),
        vec![NavigationRequest::surface(
            second_surface,
            NavigationOperation::Forward
        )]
    );
}

#[test]
fn changed_geometry_and_retired_owners_refuse_stale_claims() {
    let mut fixture = HistoryFixture::new();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), at);
    fixture.app.update();
    fixture
        .app
        .world_mut()
        .get_mut::<PaneFrame>(fixture.surface)
        .unwrap()
        .width = 300.0;
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(1))
            .is_empty()
    );
    fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), Instant::now());
    fixture.app.update();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.surface)
        .remove::<vmux_layout::Browser>();
    assert!(
        fixture
            .claim(NavigationOperation::Back, Instant::now())
            .is_empty()
    );
}

#[test]
fn stale_or_unsupported_samples_cannot_authorize_navigation() {
    let mut fixture = HistoryFixture::new();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), at);
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(301))
            .is_empty()
    );
    for phase in [WheelPhase::Cancel, WheelPhase::Unsupported] {
        fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), at);
        fixture.wheel(phase, Vec2::ZERO, at);
        assert!(fixture.claim(NavigationOperation::Back, at).is_empty());
    }
    fixture.wheel(WheelPhase::Begin, Vec2::new(f32::NAN, 0.0), at);
    assert!(fixture.claim(NavigationOperation::Back, at).is_empty());
}

#[test]
fn raw_origin_precision_and_modifiers_are_checked_before_history_capture() {
    for refusal in 0..6 {
        let mut fixture = HistoryFixture::new();
        let at = Instant::now();
        let mut input = NativeWheelInput {
            window: Some(fixture.window),
            position: Vec2::new(50.0, 50.0),
            delta: Vec2::new(-240.0, 0.0),
            phase: WheelPhase::Begin,
            at,
            has_native_event: true,
            precise: true,
            modifiers: Default::default(),
        };
        match refusal {
            0 => input.has_native_event = false,
            1 => input.precise = false,
            2 => input.modifiers.ctrl = true,
            3 => input.modifiers.alt = true,
            4 => input.modifiers.shift = true,
            5 => input.modifiers.super_key = true,
            _ => unreachable!(),
        }
        fixture.app.world_mut().write_message(input);
        assert!(fixture.claim(NavigationOperation::Back, at).is_empty());
        let fresh = Instant::now();
        fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), fresh);
        assert_eq!(
            fixture.claim(NavigationOperation::Back, fresh),
            vec![NavigationRequest::surface(
                fixture.surface,
                NavigationOperation::Back
            )]
        );
    }
}

#[test]
fn buffered_requests_expire_when_native_input_is_no_longer_recent() {
    let mut fixture = HistoryFixture::new();
    let at = Instant::now() - Duration::from_secs(1);
    fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), at);
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(16))
            .is_empty()
    );
}

#[test]
fn requests_observed_before_physical_eligibility_do_not_consume_that_gesture() {
    let mut fixture = HistoryFixture::new();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(-40.0, 0.0), at);
    fixture.wheel(
        WheelPhase::Changed,
        Vec2::new(-180.0, 0.0),
        at + Duration::from_millis(32),
    );
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(16))
            .is_empty()
    );
    assert_eq!(
        fixture.claim(NavigationOperation::Back, at + Duration::from_millis(33)),
        vec![NavigationRequest::surface(
            fixture.surface,
            NavigationOperation::Back
        )]
    );
}

#[test]
fn later_samples_of_the_same_gesture_preserve_an_already_observed_request() {
    let mut fixture = HistoryFixture::new();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(-220.0, 0.0), at);
    fixture.wheel(
        WheelPhase::Changed,
        Vec2::new(-20.0, 0.0),
        at + Duration::from_millis(32),
    );
    assert_eq!(
        fixture.claim(NavigationOperation::Back, at + Duration::from_millis(16)),
        vec![NavigationRequest::surface(
            fixture.surface,
            NavigationOperation::Back
        )]
    );
}

#[test]
fn late_input_and_old_claims_cannot_rearm_a_canceled_or_newer_gesture() {
    let mut fixture = HistoryFixture::new();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), at);
    fixture.wheel(
        WheelPhase::Cancel,
        Vec2::ZERO,
        at + Duration::from_millis(32),
    );
    fixture.wheel(
        WheelPhase::Begin,
        Vec2::new(-240.0, 0.0),
        at + Duration::from_millis(16),
    );
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(33))
            .is_empty()
    );
    fixture.wheel(
        WheelPhase::Begin,
        Vec2::new(-240.0, 0.0),
        at + Duration::from_millis(48),
    );
    assert!(
        fixture
            .claim(NavigationOperation::Back, at + Duration::from_millis(40))
            .is_empty()
    );
    assert_eq!(
        fixture.claim(NavigationOperation::Back, at + Duration::from_millis(49)),
        vec![NavigationRequest::surface(
            fixture.surface,
            NavigationOperation::Back
        )]
    );
}

#[test]
fn current_surface_window_and_blocking_changes_refuse_claims_before_publication() {
    for change in 0..3 {
        let mut fixture = HistoryFixture::new();
        let at = Instant::now();
        fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), at);
        fixture.app.update();
        let stack = fixture
            .app
            .world()
            .get::<ChildOf>(fixture.surface)
            .unwrap()
            .parent();
        match change {
            0 => {
                fixture.app.world_mut().entity_mut(stack).insert(
                    vmux_layout::page_slot::Current::new(None, PageMetadata::default()),
                );
            }
            1 => {
                let other = fixture.app.world_mut().spawn(Window::default()).id();
                fixture.app.world_mut().entity_mut(stack).insert((
                    bevy_cef::prelude::HostWindow(other),
                    vmux_layout::window::WindowHost(other),
                ));
            }
            2 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.surface)
                    .insert(vmux_layout::hosted_page::SurfaceBlocked);
            }
            _ => unreachable!(),
        }
        assert!(
            fixture
                .claim(NavigationOperation::Back, at + Duration::from_millis(1))
                .is_empty()
        );
    }
}

#[test]
fn overlapping_current_surfaces_cannot_choose_a_history_owner() {
    let mut fixture = HistoryFixture::new();
    let stack = fixture
        .app
        .world_mut()
        .spawn((
            bevy_cef::prelude::HostWindow(fixture.window),
            vmux_layout::window::WindowHost(fixture.window),
        ))
        .id();
    let other = fixture
        .app
        .world_mut()
        .spawn((
            vmux_layout::Browser,
            PaneFrame {
                left: 10.0,
                top: 20.0,
                width: 200.0,
                height: 100.0,
            },
            ChildOf(stack),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(stack)
        .insert(vmux_layout::page_slot::Current::new(
            Some(other),
            PageMetadata::default(),
        ));
    fixture.app.update();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), at);
    assert!(fixture.claim(NavigationOperation::Back, at).is_empty());
    assert!(
        fixture
            .claim_surface(other, NavigationOperation::Back, at)
            .is_empty()
    );
}

#[test]
fn native_queue_loss_invalidates_already_accumulated_input() {
    let mut fixture = HistoryFixture::new();
    let at = Instant::now();
    fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), at);
    fixture.app.update();
    let inbox = fixture
        .app
        .world_mut()
        .query::<&vmux_input::WheelInbox>()
        .single(fixture.app.world())
        .unwrap()
        .clone();
    for _ in 0..257 {
        inbox.queue.record(NativeWheelInput {
            window: Some(fixture.window),
            position: Vec2::new(50.0, 50.0),
            delta: Vec2::ZERO,
            phase: WheelPhase::Changed,
            at,
            has_native_event: true,
            precise: true,
            modifiers: Default::default(),
        });
    }
    assert!(fixture.claim(NavigationOperation::Back, at).is_empty());
    fixture.wheel(WheelPhase::Begin, Vec2::new(-240.0, 0.0), Instant::now());
    assert_eq!(
        fixture.claim(NavigationOperation::Back, Instant::now()),
        vec![NavigationRequest::surface(
            fixture.surface,
            NavigationOperation::Back
        )]
    );
}
