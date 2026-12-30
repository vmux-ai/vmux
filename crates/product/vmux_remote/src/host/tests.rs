use super::*;
use vmux_api::protocol::ServiceMessage;
use vmux_api::remote::{Live, Observation, RemotePairingShowRequest, RemoteRequest, UiRemote};
use vmux_contract::account;
use vmux_ecs::time::{Clock, TimePlugin};
use vmux_ecs::{Active, Ready, UiEvent};
use vmux_flag::flag::{self, Decision};
use vmux_transport::ServiceInbound;

struct Fixture {
    app: App,
    runtime: Entity,
}

impl Fixture {
    fn new(requested: bool) -> Self {
        let mut app = App::new();
        app.add_plugins((TimePlugin, vmux_flag::RuntimePlugin, RemotePlugin));
        let mut poll = Throttle::<AuthorizationPollDeadline>::from(AUTHORIZATION_POLL_POLICY);
        poll.last_fired = Some(Instant::now());
        let runtime = app
            .world_mut()
            .spawn((
                Name::new("Remote host"),
                RemoteState {
                    enabled: requested,
                    phase: RemotePhase::Enabled,
                    error: String::new(),
                    operation_generation: 1,
                    reconcile_on_startup: false,
                },
                poll,
                ObservedAvailability(false),
                PairingVisibility(Some(Instant::now() - Duration::from_millis(1))),
            ))
            .id();
        Self { app, runtime }
    }

    fn project(&mut self) -> UiRemote {
        self.app.world_mut().run_schedule(Update);
        self.app.world_mut().run_schedule(PostUpdate);
        self.app
            .world()
            .get::<UiRemote>(self.runtime)
            .unwrap()
            .clone()
    }
}

#[test]
fn unavailable_enable_intent_preserves_the_preference_and_queues_no_native_work() {
    let mut fixture = Fixture::new(false);
    let webview = fixture.app.world_mut().spawn_empty().id();
    fixture.app.world_mut().trigger(UiEvent {
        page: webview,
        payload: RemoteRequest { enabled: true },
    });
    let view = fixture.project();
    assert!(!view.available);
    assert!(!view.requested);
    assert!(!view.error.is_empty());
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<EnableRequest>>()
            .is_empty()
    );
}

#[test]
fn hiding_expired_pairing_details_does_not_change_the_requested_preference() {
    let mut fixture = Fixture::new(true);
    let view = fixture.project();
    assert!(view.requested);
    assert!(!view.pairing_visible);
}

#[test]
fn observed_shutdown_preserves_preference_and_refuses_stale_or_foreign_runtime_phases() {
    let mut fixture = Fixture::new(true);
    let epoch = uuid::Uuid::new_v4();
    fixture
        .app
        .world_mut()
        .write_message(ServiceInbound(ServiceMessage::RemoteObserved(
            Observation {
                epoch,
                revision: 1,
                phase: RemotePhase::Stopping,
            },
        )));
    assert_eq!(fixture.project().phase, RemotePhase::Stopping);
    fixture
        .app
        .world_mut()
        .write_message(ServiceInbound(ServiceMessage::RemoteObserved(
            Observation {
                epoch,
                revision: 2,
                phase: RemotePhase::Disabled,
            },
        )));
    let stopped = fixture.project();
    assert_eq!(stopped.phase, RemotePhase::Disabled);
    assert!(stopped.requested);
    for (epoch, revision) in [(epoch, 1), (epoch, 2), (uuid::Uuid::new_v4(), 100)] {
        fixture
            .app
            .world_mut()
            .write_message(ServiceInbound(ServiceMessage::RemoteObserved(
                Observation {
                    epoch,
                    revision,
                    phase: RemotePhase::Enabled,
                },
            )));
    }
    assert_eq!(fixture.project().phase, RemotePhase::Disabled);
}

#[test]
fn signed_out_enable_intent_is_refused_and_marks_account_required() {
    let mut fixture = Fixture::new(false);
    fixture.app.world_mut().spawn((
        Live,
        Decision {
            value: flag::Value::Boolean(true),
            details: flag::Details {
                variant: None,
                reason: flag::Reason::Default,
                source: flag::Source::Default,
                snapshot: None,
                context_generation: 0,
                declaration_expiry: None,
                retained_revision: None,
            },
        },
    ));
    fixture.app.world_mut().run_schedule(Update);
    let webview = fixture.app.world_mut().spawn_empty().id();
    fixture.app.world_mut().trigger(UiEvent {
        page: webview,
        payload: RemoteRequest { enabled: true },
    });
    let view = fixture.project();
    assert!(!view.available);
    assert!(view.account_required);
    assert!(!view.requested);
    assert!(!view.error.is_empty());
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<EnableRequest>>()
            .is_empty()
    );
}

#[test]
fn signed_in_account_satisfies_relay_gate_and_sign_out_disables_remote() {
    let mut fixture = Fixture::new(true);
    fixture.app.world_mut().spawn((
        Live,
        Decision {
            value: flag::Value::Boolean(true),
            details: flag::Details {
                variant: None,
                reason: flag::Reason::Default,
                source: flag::Source::Default,
                snapshot: None,
                context_generation: 0,
                declaration_expiry: None,
                retained_revision: None,
            },
        },
    ));
    let root = fixture
        .app
        .world_mut()
        .spawn((account::Root, Active, Ready))
        .id();
    let account = fixture
        .app
        .world_mut()
        .spawn((
            account::Account,
            account::Binding {
                server: "accounts.vmux.ai:443".into(),
                account_id: Some(uuid::Uuid::new_v4().to_string()),
                credential_generation: 1,
            },
            ChildOf(root),
        ))
        .id();
    let view = fixture.project();
    assert!(view.available);
    assert!(!view.account_required);

    fixture
        .app
        .world_mut()
        .entity_mut(account)
        .remove::<account::Binding>();
    let after_sign_out = fixture.project();
    assert!(!after_sign_out.available);
    assert!(after_sign_out.account_required);
    assert!(!after_sign_out.requested);
}

#[test]
fn observed_unentitled_surfaces_in_ui_and_clears_pending_pairing() {
    let mut fixture = Fixture::new(true);
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.runtime)
        .insert(RemotePairingRegistration {
            relay_url: "https://relay.vmux.ai".into(),
            relay_token: String::new(),
            pairing_token: "pairing".into(),
            deadline: Instant::now() + Duration::from_secs(20),
            query_in_flight: false,
        });
    let epoch = uuid::Uuid::new_v4();
    fixture
        .app
        .world_mut()
        .write_message(ServiceInbound(ServiceMessage::RemoteObserved(
            Observation {
                epoch,
                revision: 1,
                phase: RemotePhase::Unentitled,
            },
        )));
    let view = fixture.project();
    assert_eq!(view.phase, RemotePhase::Unentitled);
    assert!(view.error.is_empty());
    assert!(
        fixture
            .app
            .world()
            .get::<RemotePairingRegistration>(fixture.runtime)
            .is_none()
    );
}

#[test]
fn pairing_poll_rearms_on_early_wake_and_expires_on_fake_clock() {
    let mut fixture = Fixture::new(true);
    let clock = Clock::fake(0);
    let start = clock.now();
    fixture.app.insert_resource(clock.clone());
    let mut poll = Throttle::<AuthorizationPollDeadline>::from(AUTHORIZATION_POLL_POLICY);
    poll.last_fired = Some(start);
    fixture.app.world_mut().entity_mut(fixture.runtime).insert((
        RemoteState {
            enabled: true,
            phase: RemotePhase::Enabled,
            error: String::new(),
            operation_generation: 1,
            reconcile_on_startup: false,
        },
        poll,
        RemotePairingInfo {
            pairing_url: "https://relay.example/pair".into(),
            pairing_deep_link: "vmux://pair".into(),
            relay_token: "relay".into(),
            pairing_token: "token".into(),
        },
        PairingVisibility(None),
    ));
    let webview = fixture.app.world_mut().spawn_empty().id();
    fixture.app.world_mut().trigger(UiEvent {
        page: webview,
        payload: RemotePairingShowRequest,
    });
    assert!(fixture.project().pairing_visible);

    clock.advance(Duration::from_millis(500));
    fixture
        .app
        .world_mut()
        .get_mut::<Throttle<access::AuthorizationPollDeadline>>(fixture.runtime)
        .unwrap()
        .trailing_due = None;
    assert!(fixture.project().pairing_visible);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Throttle<access::AuthorizationPollDeadline>>(fixture.runtime)
            .and_then(|throttle| throttle.trailing_due),
        Some(start + Duration::from_secs(1))
    );

    clock.advance(PairingVisibility::DURATION);
    let expired = fixture.project();
    assert!(!expired.pairing_visible);
    assert!(
        fixture
            .app
            .world()
            .get::<PairingVisibility>(fixture.runtime)
            .unwrap()
            .0
            .is_none()
    );
}
