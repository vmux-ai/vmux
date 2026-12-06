use std::collections::BTreeMap;
use std::time::Duration;

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::channel::{AsyncChannel, ChannelSender};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, DeadlineReached};

use driver::UpdateDriver;

mod driver;

#[derive(Clone, Debug, Default)]
pub struct UpdatePlugin {
    pub config: UpdateConfig,
}

impl UpdatePlugin {
    pub fn new(config: UpdateConfig) -> Self {
        Self { config }
    }
}

impl Plugin for UpdatePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<DeadlinePlugin<UpdatePollDeadline>>() {
            app.add_plugins(DeadlinePlugin::<UpdatePollDeadline>::default());
        }
        app.insert_resource(self.config.clone())
            .init_resource::<UpdatePolicy>()
            .init_resource::<UpdateStatus>()
            .add_message::<CheckUpdatesRequest>()
            .configure_sets(Update, (UpdateSet::Apply, UpdateSet::Schedule).chain())
            .add_observer(on_poll_deadline)
            .add_systems(Startup, spawn_checker)
            .add_systems(Update, apply_progress.in_set(UpdateSet::Apply))
            .add_systems(Update, schedule_check.in_set(UpdateSet::Schedule));
    }
}

#[vmux_ecs::system_set]
pub enum UpdateSet {
    Apply,
    Schedule,
}

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct UpdateConfig {
    pub endpoints: BTreeMap<String, String>,
    pub pubkey: String,
    pub initial_delay: Duration,
    pub poll_interval: Duration,
    pub current_version: String,
}

impl Default for UpdateConfig {
    fn default() -> Self {
        Self {
            endpoints: BTreeMap::new(),
            pubkey: String::new(),
            initial_delay: Duration::from_secs(5),
            poll_interval: Duration::from_secs(3600),
            current_version: String::new(),
        }
    }
}

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct UpdatePolicy {
    pub active_channel: String,
    pub auto_check: bool,
}

impl Default for UpdatePolicy {
    fn default() -> Self {
        Self {
            active_channel: "stable".to_string(),
            auto_check: true,
        }
    }
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckUpdatesRequest {
    pub force: bool,
    pub channel: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    Downloading,
    Installing,
    ReadyToRestart,
    UpToDate,
    Failed,
    Unavailable,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateStatus {
    pub phase: UpdatePhase,
    pub version: Option<String>,
    pub downloaded: u64,
    pub total: u64,
    pub error: Option<String>,
}

impl From<UpdatePhase> for UpdateStatus {
    fn from(phase: UpdatePhase) -> Self {
        Self {
            phase,
            ..Self::default()
        }
    }
}

struct UpdatePollDeadline;

pub(crate) enum UpdateEvent {
    Progress(UpdateStatus),
    Done(Result<Option<String>, String>),
}

#[derive(Component)]
struct UpdateChecker {
    sender: ChannelSender<UpdateEvent>,
    next_poll_delay: Duration,
    poll_due: bool,
    done: bool,
    in_flight: bool,
    channel: Option<String>,
}

pub(crate) fn progress_step(downloaded: u64, total: u64, last_marker: u64) -> Option<u64> {
    let marker = match downloaded.saturating_mul(100).checked_div(total) {
        Some(pct) => pct.min(100),
        None => downloaded / (512 * 1024),
    };
    (marker > last_marker).then_some(marker)
}

fn should_start_check(
    manual_requested: bool,
    auto_check: bool,
    automatic_due: bool,
    channel_changed: bool,
) -> bool {
    manual_requested || channel_changed || (auto_check && automatic_due)
}

fn spawn_checker(mut commands: Commands, config: Res<UpdateConfig>) {
    let (sender, channel) = AsyncChannel::unbounded();
    commands.spawn((
        Name::new("Update checker"),
        channel,
        UpdateChecker {
            sender,
            next_poll_delay: config.initial_delay,
            poll_due: false,
            done: false,
            in_flight: false,
            channel: None,
        },
    ));
}

fn on_poll_deadline(
    reached: On<DeadlineReached<UpdatePollDeadline>>,
    mut checkers: Query<&mut UpdateChecker>,
) {
    if let Ok(mut checker) = checkers.get_mut(reached.entity) {
        checker.poll_due = true;
    }
}

fn apply_progress(
    checker: Single<(&mut UpdateChecker, &AsyncChannel<UpdateEvent>)>,
    mut status: ResMut<UpdateStatus>,
) {
    let (mut checker, channel) = checker.into_inner();
    let mut progress_items = Vec::new();
    let mut completions = Vec::new();
    for event in channel.drain() {
        match event {
            UpdateEvent::Progress(progress) => progress_items.push(progress),
            UpdateEvent::Done(done) => completions.push(done),
        }
    }
    for progress in progress_items {
        *status = progress;
    }
    for completion in completions {
        checker.in_flight = false;
        match completion {
            Ok(None) => {
                *status = UpdateStatus::from(UpdatePhase::UpToDate);
                tracing::debug!("no update available");
            }
            Ok(Some(version)) => {
                tracing::info!("update v{version} installed, will take effect on next launch");
                *status = UpdateStatus {
                    phase: UpdatePhase::ReadyToRestart,
                    version: Some(version),
                    ..UpdateStatus::default()
                };
                checker.done = true;
            }
            Err(error) => {
                tracing::debug!("update check failed: {error}");
                *status = UpdateStatus {
                    phase: UpdatePhase::Failed,
                    error: Some(error),
                    ..UpdateStatus::default()
                };
            }
        }
    }
}

fn config_endpoint<'a>(config: &'a UpdateConfig, channel: &str) -> Option<&'a str> {
    config
        .endpoints
        .get(channel)
        .map(String::as_str)
        .filter(|endpoint| !endpoint.is_empty())
}

#[allow(clippy::too_many_arguments)]
fn schedule_check(
    checker: Single<(
        Entity,
        &mut UpdateChecker,
        Option<&Deadline<UpdatePollDeadline>>,
    )>,
    config: Res<UpdateConfig>,
    policy: Res<UpdatePolicy>,
    clock: Res<Clock>,
    wake: Option<Res<JobWake>>,
    mut status: ResMut<UpdateStatus>,
    mut requests: MessageReader<CheckUpdatesRequest>,
    mut commands: Commands,
) {
    let mut manual_requested = false;
    let mut force = false;
    let mut requested_channel = None;
    for request in requests.read() {
        manual_requested = true;
        force |= request.force;
        if let Some(channel) = &request.channel {
            requested_channel = Some(channel.clone());
        }
    }
    let (entity, mut checker, deadline) = checker.into_inner();
    if checker.in_flight {
        if deadline.is_some() {
            commands
                .entity(entity)
                .remove::<Deadline<UpdatePollDeadline>>();
        }
        checker.poll_due = false;
        return;
    }
    let channel_changed = checker
        .channel
        .as_deref()
        .is_some_and(|channel| channel != policy.active_channel);
    if channel_changed {
        checker.done = false;
    }
    if checker.channel.is_none() || channel_changed {
        checker.channel = Some(policy.active_channel.clone());
    }
    if force {
        checker.done = false;
    }
    if checker.done {
        if deadline.is_some() {
            commands
                .entity(entity)
                .remove::<Deadline<UpdatePollDeadline>>();
        }
        checker.poll_due = false;
        return;
    }
    let target_channel = requested_channel
        .as_deref()
        .unwrap_or(policy.active_channel.as_str());
    let Some(endpoint) = config_endpoint(&config, target_channel) else {
        if deadline.is_some() {
            commands
                .entity(entity)
                .remove::<Deadline<UpdatePollDeadline>>();
        }
        checker.poll_due = false;
        if status.phase != UpdatePhase::Unavailable {
            *status = UpdateStatus::from(UpdatePhase::Unavailable);
        }
        return;
    };
    let automatic_due = policy.auto_check && checker.poll_due;
    if !policy.auto_check {
        if deadline.is_some() {
            commands
                .entity(entity)
                .remove::<Deadline<UpdatePollDeadline>>();
        }
        checker.poll_due = false;
    }
    if !should_start_check(
        manual_requested,
        policy.auto_check,
        automatic_due,
        channel_changed,
    ) {
        if policy.auto_check && deadline.is_none() {
            commands
                .entity(entity)
                .insert(Deadline::<UpdatePollDeadline>::after(
                    &clock,
                    checker.next_poll_delay,
                ));
        }
        return;
    }
    if deadline.is_some() {
        commands
            .entity(entity)
            .remove::<Deadline<UpdatePollDeadline>>();
    }
    checker.next_poll_delay = config.poll_interval;
    checker.poll_due = false;
    checker.in_flight = true;
    *status = UpdateStatus::from(UpdatePhase::Checking);
    UpdateDriver::spawn(
        config.current_version.clone(),
        endpoint.to_string(),
        config.pubkey.clone(),
        checker.sender.clone(),
        wake.as_deref().map(|wake| wake.0.clone()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_app(config: UpdateConfig, policy: UpdatePolicy) -> (App, Clock) {
        let clock = Clock::fake(1_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .insert_resource(policy)
            .add_plugins(UpdatePlugin::new(config));
        (app, clock)
    }

    fn test_config(version: &str, endpoints: &[(&str, &str)]) -> UpdateConfig {
        let mut map = BTreeMap::new();
        for (channel, url) in endpoints {
            map.insert((*channel).to_string(), (*url).to_string());
        }
        UpdateConfig {
            endpoints: map,
            current_version: version.to_string(),
            ..UpdateConfig::default()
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
        let config = test_config(
            "1.0.0",
            &[("stable", "https://example.com/stable.json"), ("empty", "")],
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
        assert!(should_start_check(true, false, false, false));
    }

    #[test]
    fn automatic_update_check_requires_enabled_policy_and_due_deadline() {
        assert!(should_start_check(false, true, true, false));
        assert!(!should_start_check(false, false, true, false));
        assert!(!should_start_check(false, true, false, false));
    }

    #[test]
    fn changing_release_channel_checks_immediately() {
        assert!(should_start_check(false, false, false, true));
    }

    #[test]
    fn missing_endpoint_marks_status_unavailable() {
        let config = test_config("1.0.0", &[("stable", "")]);
        let (mut app, _) = test_app(config, UpdatePolicy::default());

        app.update();

        assert_eq!(
            *app.world().resource::<UpdateStatus>(),
            UpdateStatus::from(UpdatePhase::Unavailable)
        );
    }

    #[test]
    fn progress_and_completion_channels_drive_status_transitions() {
        let config = test_config("1.0.0", &[("stable", "https://example.com/u")]);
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
            let _ = checker.sender.send(UpdateEvent::Progress(UpdateStatus {
                phase: UpdatePhase::Downloading,
                version: Some("2.0.0".into()),
                downloaded: 50,
                total: 100,
                error: None,
            }));
        }
        app.update();
        assert_eq!(
            *app.world().resource::<UpdateStatus>(),
            UpdateStatus {
                phase: UpdatePhase::Downloading,
                version: Some("2.0.0".into()),
                downloaded: 50,
                total: 100,
                error: None
            }
        );

        {
            let mut query = app.world_mut().query::<&mut UpdateChecker>();
            let checker = query.single_mut(app.world_mut()).unwrap();
            let _ = checker.sender.send(UpdateEvent::Progress(UpdateStatus {
                phase: UpdatePhase::Installing,
                version: Some("2.0.0".into()),
                ..UpdateStatus::default()
            }));
            let _ = checker
                .sender
                .send(UpdateEvent::Done(Ok(Some("2.0.0".into()))));
        }
        app.update();
        assert_eq!(
            *app.world().resource::<UpdateStatus>(),
            UpdateStatus {
                phase: UpdatePhase::ReadyToRestart,
                version: Some("2.0.0".into()),
                ..UpdateStatus::default()
            }
        );
        let mut query = app.world_mut().query::<&UpdateChecker>();
        let checker = query.single(app.world()).unwrap();
        assert!(checker.done);
        assert!(!checker.in_flight);
    }

    #[test]
    fn failure_and_up_to_date_clear_in_flight_without_marking_done() {
        let config = test_config("1.0.0", &[("stable", "https://example.com/u")]);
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
            let _ = checker.sender.send(UpdateEvent::Done(Ok(None)));
        }
        app.update();
        assert_eq!(
            *app.world().resource::<UpdateStatus>(),
            UpdateStatus::from(UpdatePhase::UpToDate)
        );

        {
            let mut query = app.world_mut().query::<&mut UpdateChecker>();
            let mut checker = query.single_mut(app.world_mut()).unwrap();
            checker.in_flight = true;
            let _ = checker
                .sender
                .send(UpdateEvent::Done(Err("network down".into())));
        }
        app.update();
        assert_eq!(
            *app.world().resource::<UpdateStatus>(),
            UpdateStatus {
                phase: UpdatePhase::Failed,
                error: Some("network down".into()),
                ..UpdateStatus::default()
            }
        );
        let mut query = app.world_mut().query::<&UpdateChecker>();
        let checker = query.single(app.world()).unwrap();
        assert!(!checker.done);
        assert!(!checker.in_flight);
    }

    #[test]
    fn automatic_poll_arms_deadline_only_when_enabled() {
        let mut config = test_config("1.0.0", &[("stable", "https://example.com/u")]);
        config.initial_delay = Duration::from_secs(5);
        let (mut app, clock) = test_app(config, UpdatePolicy::default());

        app.update();
        let mut deadlines = app.world_mut().query::<&Deadline<UpdatePollDeadline>>();
        assert_eq!(
            deadlines.single(app.world()).unwrap().instant(),
            clock.now() + Duration::from_secs(5)
        );

        app.world_mut().resource_mut::<UpdatePolicy>().auto_check = false;
        app.update();
        let mut deadlines = app.world_mut().query::<&Deadline<UpdatePollDeadline>>();
        assert!(deadlines.single(app.world()).is_err());
    }

    #[test]
    fn channel_change_resets_done_and_force_request_checks_override_channel() {
        let config = test_config(
            "1.0.0",
            &[("stable", "https://example.com/stable"), ("preview", "")],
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
            *app.world().resource::<UpdateStatus>(),
            UpdateStatus::from(UpdatePhase::Unavailable)
        );
        let mut query = app.world_mut().query::<&UpdateChecker>();
        assert!(!query.single(app.world()).unwrap().done);
    }

    #[test]
    fn channel_change_during_in_flight_check_survives_install_completion() {
        let config = test_config(
            "1.0.0",
            &[("stable", "https://example.com/stable"), ("preview", "")],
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
            .resource_mut::<UpdatePolicy>()
            .active_channel = "preview".to_string();
        app.update();

        {
            let mut query = app.world_mut().query::<&UpdateChecker>();
            let checker = query.single(app.world()).unwrap();
            let _ = checker
                .sender
                .send(UpdateEvent::Done(Ok(Some("1.1.0".into()))));
        }
        app.update();

        assert_eq!(
            *app.world().resource::<UpdateStatus>(),
            UpdateStatus::from(UpdatePhase::Unavailable)
        );
        let mut query = app.world_mut().query::<&UpdateChecker>();
        let checker = query.single(app.world()).unwrap();
        assert!(!checker.done);
        assert_eq!(checker.channel.as_deref(), Some("preview"));
    }
}
