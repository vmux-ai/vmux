#![cfg(feature = "notify")]

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_job::JobsPlugin;
use vmux_os::notify::{
    ActiveNotification, DismissNotificationRequest, NotificationBackend, NotificationClicked,
    NotificationDelivered, NotificationDismissed, NotificationDryRunLog, NotificationFailed,
    NotificationId, NotificationPermission, NotificationPermissionState, NotificationUrgency,
    NotifyPlugin, NotifySet, ShowNotificationRequest,
};

#[derive(Resource, Default)]
struct ObservedEvents {
    delivered_messages: Vec<NotificationId>,
    delivered_observers: Vec<(NotificationId, bool)>,
    clicked_observers: Vec<NotificationId>,
    dismissed_messages: Vec<NotificationId>,
    dismissed_observers: Vec<NotificationId>,
    failed_messages: Vec<(NotificationId, String)>,
    failed_observers: Vec<(NotificationId, String)>,
}

fn record_messages(
    mut delivered: MessageReader<NotificationDelivered>,
    mut dismissed: MessageReader<NotificationDismissed>,
    mut observed: ResMut<ObservedEvents>,
) {
    for event in delivered.read() {
        observed.delivered_messages.push(event.id);
    }
    for event in dismissed.read() {
        observed.dismissed_messages.push(event.id);
    }
}

fn record_failures(
    mut failed: MessageReader<NotificationFailed>,
    mut observed: ResMut<ObservedEvents>,
) {
    for event in failed.read() {
        observed
            .failed_messages
            .push((event.id, event.reason.clone()));
    }
}

fn observe_delivered(
    trigger: On<NotificationDelivered>,
    active: Query<&ActiveNotification>,
    mut observed: ResMut<ObservedEvents>,
) {
    let id = trigger.event().id;
    let entity_present = active.iter().any(|item| item.id == id);
    observed.delivered_observers.push((id, entity_present));
}

fn observe_clicked(trigger: On<NotificationClicked>, mut observed: ResMut<ObservedEvents>) {
    observed.clicked_observers.push(trigger.event().id);
}

fn observe_dismissed(trigger: On<NotificationDismissed>, mut observed: ResMut<ObservedEvents>) {
    observed.dismissed_observers.push(trigger.event().id);
}

fn observe_failed(trigger: On<NotificationFailed>, mut observed: ResMut<ObservedEvents>) {
    let event = trigger.event();
    observed
        .failed_observers
        .push((event.id, event.reason.clone()));
}

fn dry_run_app() -> App {
    let mut app = App::new();
    app.add_plugins((JobsPlugin, NotifyPlugin))
        .insert_resource(NotificationBackend::DryRun)
        .init_resource::<ObservedEvents>()
        .add_observer(observe_delivered)
        .add_observer(observe_clicked)
        .add_observer(observe_dismissed)
        .add_observer(observe_failed)
        .add_systems(
            Update,
            (record_messages, record_failures).after(NotifySet::Retire),
        );
    app
}

fn active_notifications(app: &mut App) -> Vec<ActiveNotification> {
    let world = app.world_mut();
    let mut query = world.query::<&ActiveNotification>();
    query.iter(world).cloned().collect()
}

fn dry_run_log(app: &mut App) -> NotificationDryRunLog {
    let world = app.world_mut();
    world
        .query::<&NotificationDryRunLog>()
        .single(world)
        .expect("dry-run log entity")
        .clone()
}

#[test]
fn dry_run_delivery_spawns_active_entity_and_emits_message_and_observer() {
    let mut app = dry_run_app();
    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(1),
        title: "  Build Complete  ".to_string(),
        body: "  All 42 checks passed  ".to_string(),
        subtitle: Some("  CI Pipeline  ".to_string()),
        urgency: NotificationUrgency::Critical,
        silent: true,
    });

    app.update();

    let active = active_notifications(&mut app);
    assert_eq!(
        active,
        vec![ActiveNotification {
            id: NotificationId(1),
            title: "Build Complete".to_string(),
            body: "All 42 checks passed".to_string(),
            subtitle: Some("CI Pipeline".to_string()),
            urgency: NotificationUrgency::Critical,
            silent: true,
        }]
    );

    let log = dry_run_log(&mut app);
    assert_eq!(log.dispatched, active);
    assert!(log.dismissed.is_empty());

    let observed = app.world().resource::<ObservedEvents>();
    assert_eq!(observed.delivered_messages, vec![NotificationId(1)]);
    assert_eq!(
        observed.delivered_observers,
        vec![(NotificationId(1), true)]
    );
    assert!(observed.failed_messages.is_empty());
    assert!(observed.failed_observers.is_empty());
}

#[test]
fn validation_rejects_empty_title_or_body_and_normalizes_blank_subtitle() {
    let mut app = dry_run_app();
    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(10),
        title: "   ".to_string(),
        body: "Body".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });
    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(11),
        title: "Title".to_string(),
        body: "\n\t ".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });
    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(12),
        title: "Valid".to_string(),
        body: "Payload".to_string(),
        subtitle: Some("   ".to_string()),
        urgency: NotificationUrgency::Low,
        silent: false,
    });

    app.update();

    let active = active_notifications(&mut app);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, NotificationId(12));
    assert_eq!(active[0].subtitle, None);

    let log = dry_run_log(&mut app);
    assert_eq!(log.dispatched.len(), 1);
    assert_eq!(log.dispatched[0].id, NotificationId(12));

    let observed = app.world().resource::<ObservedEvents>();
    assert_eq!(observed.delivered_messages, vec![NotificationId(12)]);
    assert_eq!(observed.failed_messages.len(), 2);
    assert_eq!(observed.failed_messages[0].0, NotificationId(10));
    assert!(observed.failed_messages[0].1.contains("title"));
    assert_eq!(observed.failed_messages[1].0, NotificationId(11));
    assert!(observed.failed_messages[1].1.contains("body"));
    assert_eq!(observed.failed_observers, observed.failed_messages);
}

#[test]
fn permission_denied_rejects_delivery_without_spawning_or_logging() {
    let mut app = dry_run_app();
    let world = app.world_mut();
    world
        .query::<&mut NotificationPermissionState>()
        .single_mut(world)
        .expect("permission state entity")
        .status = NotificationPermission::Denied;
    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(20),
        title: "Alert".to_string(),
        body: "Blocked".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });

    app.update();

    assert!(active_notifications(&mut app).is_empty());
    assert!(dry_run_log(&mut app).dispatched.is_empty());

    let observed = app.world().resource::<ObservedEvents>();
    assert!(observed.delivered_messages.is_empty());
    assert!(observed.delivered_observers.is_empty());
    assert_eq!(observed.failed_messages.len(), 1);
    assert_eq!(observed.failed_messages[0].0, NotificationId(20));
    assert!(observed.failed_messages[0].1.contains("permission denied"));
    assert_eq!(observed.failed_observers, observed.failed_messages);

    let world = app.world_mut();
    world
        .query::<&mut NotificationPermissionState>()
        .single_mut(world)
        .expect("permission state entity")
        .status = NotificationPermission::Granted;
    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(20),
        title: "Alert".to_string(),
        body: "Allowed".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });

    app.update();

    assert_eq!(active_notifications(&mut app).len(), 1);
    assert_eq!(
        app.world().resource::<ObservedEvents>().delivered_messages,
        vec![NotificationId(20)]
    );
}

#[test]
fn dismiss_request_despawns_active_entity_and_allows_id_reuse() {
    let mut app = dry_run_app();
    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(30),
        title: "First".to_string(),
        body: "Active".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });
    app.update();
    assert_eq!(active_notifications(&mut app).len(), 1);

    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(30),
        title: "Duplicate".to_string(),
        body: "Rejected".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });
    app.update();
    assert_eq!(active_notifications(&mut app).len(), 1);
    assert_eq!(
        app.world()
            .resource::<ObservedEvents>()
            .failed_messages
            .len(),
        1
    );

    app.world_mut().write_message(DismissNotificationRequest {
        id: NotificationId(30),
    });
    app.world_mut().write_message(DismissNotificationRequest {
        id: NotificationId(999),
    });
    app.update();

    assert!(active_notifications(&mut app).is_empty());
    let log = dry_run_log(&mut app);
    assert_eq!(log.dismissed, vec![NotificationId(30)]);

    let observed = app.world().resource::<ObservedEvents>();
    assert_eq!(observed.dismissed_messages, vec![NotificationId(30)]);
    assert_eq!(observed.dismissed_observers, vec![NotificationId(30)]);

    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(30),
        title: "Reused".to_string(),
        body: "Accepted after dismiss".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });
    app.update();

    let active = active_notifications(&mut app);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].title, "Reused");
}

#[test]
fn click_message_and_trigger_both_despawn_active_notification() {
    let mut app = dry_run_app();
    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(40),
        title: "Via Message".to_string(),
        body: "Click me".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });
    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(41),
        title: "Via Trigger".to_string(),
        body: "Click me too".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });
    app.update();
    assert_eq!(active_notifications(&mut app).len(), 2);

    app.world_mut().write_message(NotificationClicked {
        id: NotificationId(40),
    });
    app.update();

    let remaining = active_notifications(&mut app);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, NotificationId(41));
    assert_eq!(
        app.world().resource::<ObservedEvents>().clicked_observers,
        vec![NotificationId(40)]
    );

    app.world_mut().trigger(NotificationClicked {
        id: NotificationId(41),
    });
    app.update();

    assert!(active_notifications(&mut app).is_empty());
    assert_eq!(
        app.world().resource::<ObservedEvents>().clicked_observers,
        vec![NotificationId(40), NotificationId(41)]
    );
}

#[test]
fn dry_run_fail_next_emits_failure_and_recovers_for_next_request() {
    let mut app = dry_run_app();
    let world = app.world_mut();
    world
        .query::<&mut NotificationDryRunLog>()
        .single_mut(world)
        .expect("dry-run log entity")
        .fail_next = Some("simulated transport outage".to_string());

    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(50),
        title: "Transient".to_string(),
        body: "Should fail once".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });
    app.world_mut().write_message(ShowNotificationRequest {
        id: NotificationId(51),
        title: "Next".to_string(),
        body: "Should succeed".to_string(),
        subtitle: None,
        urgency: NotificationUrgency::Normal,
        silent: false,
    });

    app.update();

    let active = active_notifications(&mut app);
    assert_eq!(active.len(), 1);
    assert_eq!(active[0].id, NotificationId(51));

    let observed = app.world().resource::<ObservedEvents>();
    assert_eq!(
        observed.failed_messages,
        vec![(NotificationId(50), "simulated transport outage".to_string())]
    );
    assert_eq!(observed.failed_observers, observed.failed_messages);
    assert_eq!(observed.delivered_messages, vec![NotificationId(51)]);
}
