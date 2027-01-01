use vmux_ecs::TaskError;
use vmux_ecs::time::{Clock, ClockAdvanced, Deadline, Instant};
use vmux_test::Driver;

use super::*;

fn update_status(app: &mut App) -> UpdateStatus {
    app.world_mut()
        .query::<&UpdateStatus>()
        .single(app.world())
        .expect("single UpdateStatus")
        .clone()
}

fn test_app(config: UpdateConfig, policy: UpdatePolicy) -> (App, Clock) {
    let mut app = App::new();
    let clock = Driver(&mut app).init_harness(1_000);
    app.world_mut().spawn((Name::new("Update policy"), policy));
    app.add_plugins(UpdatePlugin::new(config));
    (app, clock)
}

fn config_with(endpoints: &[(&str, &str)], initial_delay: Option<Duration>) -> UpdateConfig {
    let mut config = UpdateConfig {
        current_version: "1.0.0".into(),
        endpoints: endpoints
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        ..Default::default()
    };
    if let Some(delay) = initial_delay {
        config.initial_delay = delay;
    }
    config
}

fn status_with(phase: UpdatePhase) -> UpdateStatus {
    UpdateStatus {
        phase,
        ..Default::default()
    }
}

#[test]
fn default_config_checks_after_launch_and_hourly() {
    let config = UpdateConfig::default();

    assert_eq!(config.initial_delay, Duration::from_secs(5));
    assert_eq!(config.poll_interval, Duration::from_secs(3600));
}

#[test]
fn endpoint_lookup_ignores_missing_and_empty_channels() {
    let config = config_with(
        &[("stable", "https://example.com/stable.json"), ("empty", "")],
        None,
    );
    let lookup = |channel: &str| {
        config
            .endpoints
            .get(channel)
            .map(String::as_str)
            .filter(|endpoint| !endpoint.is_empty())
    };

    assert_eq!(lookup("stable"), Some("https://example.com/stable.json"));
    assert_eq!(lookup("empty"), None);
    assert_eq!(lookup("missing"), None);
}

#[test]
fn manual_update_check_bypasses_auto_check_policy() {
    let config = config_with(&[("stable", "https://example.com/u")], None);
    let policy = UpdatePolicy {
        active_channel: "stable".to_string(),
        auto_check: false,
    };
    let (mut app, _) = test_app(config, policy);
    app.update();
    assert_eq!(update_status(&mut app), UpdateStatus::default());

    app.world_mut()
        .resource_mut::<Messages<CheckUpdatesRequest>>()
        .write(CheckUpdatesRequest {
            force: false,
            channel: None,
        });
    app.update();
    assert_eq!(update_status(&mut app), status_with(UpdatePhase::Checking));
}

#[test]
fn automatic_update_check_requires_enabled_policy_and_due_deadline() {
    let disabled_config = config_with(
        &[("stable", "https://example.com/u")],
        Some(Duration::from_secs(5)),
    );
    let (mut disabled_app, disabled_clock) = test_app(
        disabled_config,
        UpdatePolicy {
            active_channel: "stable".to_string(),
            auto_check: false,
        },
    );
    disabled_app.update();
    let _ = ClockAdvanced::from((&*disabled_clock, Duration::from_secs(10)));
    disabled_app.update();
    assert_eq!(update_status(&mut disabled_app), UpdateStatus::default());

    let enabled_config = config_with(
        &[("stable", "https://example.com/u")],
        Some(Duration::from_secs(5)),
    );
    let (mut enabled_app, enabled_clock) = test_app(enabled_config, UpdatePolicy::default());
    enabled_app.update();
    assert_eq!(update_status(&mut enabled_app), UpdateStatus::default());

    let _ = ClockAdvanced::from((&*enabled_clock, Duration::from_secs(5)));
    enabled_app.update();
    enabled_app.update();
    assert_eq!(
        update_status(&mut enabled_app),
        status_with(UpdatePhase::Checking)
    );
}

#[test]
fn changing_release_channel_checks_immediately() {
    let config = config_with(
        &[
            ("stable", "https://example.com/stable"),
            ("preview", "https://example.com/preview"),
        ],
        None,
    );
    let policy = UpdatePolicy {
        active_channel: "stable".to_string(),
        auto_check: false,
    };
    let (mut app, _) = test_app(config, policy);
    app.update();
    assert_eq!(update_status(&mut app), UpdateStatus::default());

    app.world_mut()
        .query::<&mut UpdatePolicy>()
        .single_mut(app.world_mut())
        .expect("single UpdatePolicy")
        .active_channel = "preview".to_string();
    app.update();
    assert_eq!(update_status(&mut app), status_with(UpdatePhase::Checking));
}

#[test]
fn missing_endpoint_marks_status_unavailable() {
    let config = config_with(&[("stable", "")], None);
    let (mut app, _) = test_app(config, UpdatePolicy::default());

    app.update();

    assert_eq!(
        update_status(&mut app),
        status_with(UpdatePhase::Unavailable)
    );
}

#[test]
fn progress_and_completion_channels_drive_status_transitions() {
    let config = config_with(&[("stable", "https://example.com/u")], None);
    let policy = UpdatePolicy {
        active_channel: "stable".to_string(),
        auto_check: false,
    };
    let (mut app, _) = test_app(config, policy);
    app.update();

    let downloading = UpdateStatus {
        phase: UpdatePhase::Downloading,
        version: Some("2.0.0".into()),
        downloaded: 50,
        total: 100,
        error: None,
    };
    {
        let mut query = app.world_mut().query::<&mut UpdateChecker>();
        let mut checker = query.single_mut(app.world_mut()).unwrap();
        checker.in_flight = true;
        let _ = checker.sender.send(downloading.clone());
    }
    app.update();
    assert_eq!(update_status(&mut app), downloading);

    {
        let entity = app
            .world_mut()
            .query_filtered::<Entity, With<UpdateChecker>>()
            .single(app.world())
            .unwrap();
        let checker = app.world().get::<UpdateChecker>(entity).unwrap();
        let _ = checker.sender.send(UpdateStatus {
            phase: UpdatePhase::Installing,
            version: Some("2.0.0".into()),
            ..Default::default()
        });
        app.world_mut()
            .entity_mut(entity)
            .insert(InstallOutcome("2.0.0".into()));
    }
    app.update();
    assert_eq!(
        update_status(&mut app),
        UpdateStatus {
            phase: UpdatePhase::ReadyToRestart,
            version: Some("2.0.0".into()),
            ..Default::default()
        }
    );
    let mut query = app.world_mut().query::<&UpdateChecker>();
    let checker = query.single(app.world()).unwrap();
    assert!(checker.done);
    assert!(!checker.in_flight);
}

#[test]
fn failure_and_up_to_date_clear_in_flight_without_marking_done() {
    let config = config_with(&[("stable", "https://example.com/u")], None);
    let policy = UpdatePolicy {
        active_channel: "stable".to_string(),
        auto_check: false,
    };
    let (mut app, _) = test_app(config, policy);
    app.update();

    let entity = app
        .world_mut()
        .query_filtered::<Entity, With<UpdateChecker>>()
        .single(app.world())
        .unwrap();
    {
        app.world_mut()
            .get_mut::<UpdateChecker>(entity)
            .unwrap()
            .in_flight = true;
        app.world_mut().entity_mut(entity).insert((
            PendingManifestCheck {
                current_version: "1.0.0".into(),
                endpoint: "https://example.com/u".into(),
                pubkey: String::new(),
            },
            ManifestOutcome(None),
        ));
    }
    app.update();
    assert_eq!(update_status(&mut app), status_with(UpdatePhase::UpToDate));

    {
        app.world_mut()
            .get_mut::<UpdateChecker>(entity)
            .unwrap()
            .in_flight = true;
        app.world_mut()
            .entity_mut(entity)
            .insert(TaskError::<InstallOutcome>::failed("network down".into()));
    }
    app.update();
    assert_eq!(
        update_status(&mut app),
        UpdateStatus {
            phase: UpdatePhase::Failed,
            error: Some("network down".into()),
            ..Default::default()
        }
    );
    let mut query = app.world_mut().query::<&UpdateChecker>();
    let checker = query.single(app.world()).unwrap();
    assert!(!checker.done);
    assert!(!checker.in_flight);
}

#[test]
fn automatic_poll_arms_deadline_only_when_enabled() {
    let config = config_with(
        &[("stable", "https://example.com/u")],
        Some(Duration::from_secs(5)),
    );
    let (mut app, clock) = test_app(config, UpdatePolicy::default());

    app.update();
    let mut deadlines = app.world_mut().query::<&Deadline<UpdatePollDeadline>>();
    assert_eq!(
        deadlines.single(app.world()).unwrap().at,
        Instant::from(&*clock) + Duration::from_secs(5)
    );

    app.world_mut()
        .query::<&mut UpdatePolicy>()
        .single_mut(app.world_mut())
        .expect("single UpdatePolicy")
        .auto_check = false;
    app.update();
    let mut deadlines = app.world_mut().query::<&Deadline<UpdatePollDeadline>>();
    assert!(deadlines.single(app.world()).is_err());
}

#[test]
fn channel_change_resets_done_and_force_request_checks_override_channel() {
    let config = config_with(
        &[("stable", "https://example.com/stable"), ("preview", "")],
        None,
    );
    let policy = UpdatePolicy {
        active_channel: "stable".to_string(),
        auto_check: false,
    };
    let (mut app, _) = test_app(config, policy);
    app.update();

    {
        let mut query = app.world_mut().query::<&mut UpdateChecker>();
        let mut checker = query.single_mut(app.world_mut()).unwrap();
        checker.done = true;
    }
    app.world_mut()
        .resource_mut::<Messages<CheckUpdatesRequest>>()
        .write(CheckUpdatesRequest {
            force: true,
            channel: Some("preview".into()),
        });
    app.update();
    assert_eq!(
        update_status(&mut app),
        status_with(UpdatePhase::Unavailable)
    );
    let mut query = app.world_mut().query::<&UpdateChecker>();
    assert!(!query.single(app.world()).unwrap().done);
}

#[test]
fn channel_change_during_in_flight_check_survives_install_completion() {
    let config = config_with(
        &[("stable", "https://example.com/stable"), ("preview", "")],
        None,
    );
    let policy = UpdatePolicy {
        active_channel: "stable".to_string(),
        auto_check: false,
    };
    let (mut app, _) = test_app(config, policy);
    app.update();

    {
        let mut query = app.world_mut().query::<&mut UpdateChecker>();
        let mut checker = query.single_mut(app.world_mut()).unwrap();
        checker.in_flight = true;
    }
    app.world_mut()
        .query::<&mut UpdatePolicy>()
        .single_mut(app.world_mut())
        .expect("single UpdatePolicy")
        .active_channel = "preview".to_string();
    app.update();

    {
        let entity = app
            .world_mut()
            .query_filtered::<Entity, With<UpdateChecker>>()
            .single(app.world())
            .unwrap();
        app.world_mut()
            .entity_mut(entity)
            .insert(InstallOutcome("1.1.0".into()));
    }
    app.update();

    assert_eq!(
        update_status(&mut app),
        status_with(UpdatePhase::Unavailable)
    );
    let mut query = app.world_mut().query::<&UpdateChecker>();
    let checker = query.single(app.world()).unwrap();
    assert!(!checker.done);
    assert_eq!(checker.channel.as_deref(), Some("preview"));
}

#[test]
fn parse_https_endpoint_rejects_cleartext_http() {
    assert!(UpdateEndpoint::try_from("https://releases.vmux.ai/latest.json").is_ok());
    assert!(UpdateEndpoint::try_from("http://releases.vmux.ai/latest.json").is_err());
    assert!(UpdateEndpoint::try_from("file:///tmp/latest.json").is_err());
}
