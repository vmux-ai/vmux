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

impl UpdateConfig {
    pub fn new(current_version: impl Into<String>) -> Self {
        Self {
            current_version: current_version.into(),
            ..Self::default()
        }
    }

    pub fn with_endpoint(mut self, channel: impl Into<String>, url: impl Into<String>) -> Self {
        self.endpoints.insert(channel.into(), url.into());
        self
    }

    pub fn with_pubkey(mut self, pubkey: impl Into<String>) -> Self {
        self.pubkey = pubkey.into();
        self
    }

    pub fn with_initial_delay(mut self, initial_delay: Duration) -> Self {
        self.initial_delay = initial_delay;
        self
    }

    pub fn with_poll_interval(mut self, poll_interval: Duration) -> Self {
        self.poll_interval = poll_interval;
        self
    }

    pub fn endpoint(&self, channel: &str) -> Option<&str> {
        self.endpoints
            .get(channel)
            .map(String::as_str)
            .filter(|endpoint| !endpoint.is_empty())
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

impl UpdateStatus {
    pub fn idle() -> Self {
        Self::default()
    }

    pub fn checking() -> Self {
        Self {
            phase: UpdatePhase::Checking,
            ..Self::default()
        }
    }

    pub fn downloading(version: String, downloaded: u64, total: u64) -> Self {
        Self {
            phase: UpdatePhase::Downloading,
            version: Some(version),
            downloaded,
            total,
            error: None,
        }
    }

    pub fn installing(version: String) -> Self {
        Self {
            phase: UpdatePhase::Installing,
            version: Some(version),
            ..Self::default()
        }
    }

    pub fn ready_to_restart(version: String) -> Self {
        Self {
            phase: UpdatePhase::ReadyToRestart,
            version: Some(version),
            ..Self::default()
        }
    }

    pub fn up_to_date() -> Self {
        Self {
            phase: UpdatePhase::UpToDate,
            ..Self::default()
        }
    }

    pub fn failed(error: String) -> Self {
        Self {
            phase: UpdatePhase::Failed,
            error: Some(error),
            ..Self::default()
        }
    }

    pub fn unavailable() -> Self {
        Self {
            phase: UpdatePhase::Unavailable,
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
                *status = UpdateStatus::up_to_date();
                tracing::debug!("no update available");
            }
            Ok(Some(version)) => {
                tracing::info!("update v{version} installed, will take effect on next launch");
                *status = UpdateStatus::ready_to_restart(version);
                checker.done = true;
            }
            Err(error) => {
                tracing::debug!("update check failed: {error}");
                *status = UpdateStatus::failed(error);
            }
        }
    }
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
    let Some(endpoint) = config.endpoint(target_channel) else {
        if deadline.is_some() {
            commands
                .entity(entity)
                .remove::<Deadline<UpdatePollDeadline>>();
        }
        checker.poll_due = false;
        if status.phase != UpdatePhase::Unavailable {
            *status = UpdateStatus::unavailable();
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
    *status = UpdateStatus::checking();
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

    #[test]
    fn default_config_checks_after_launch_and_hourly() {
        let config = UpdateConfig::default();

        assert_eq!(config.initial_delay, Duration::from_secs(5));
        assert_eq!(config.poll_interval, Duration::from_secs(3600));
    }

    #[test]
    fn endpoint_lookup_ignores_missing_and_empty_channels() {
        let config = UpdateConfig::new("1.0.0")
            .with_endpoint("stable", "https://example.com/stable.json")
            .with_endpoint("empty", "");

        assert_eq!(
            config.endpoint("stable"),
            Some("https://example.com/stable.json")
        );
        assert_eq!(config.endpoint("empty"), None);
        assert_eq!(config.endpoint("missing"), None);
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
        let config = UpdateConfig::new("1.0.0").with_endpoint("stable", "");
        let (mut app, _) = test_app(config, UpdatePolicy::default());

        app.update();

        assert_eq!(
            *app.world().resource::<UpdateStatus>(),
            UpdateStatus::unavailable()
        );
    }

    #[test]
    fn progress_and_completion_channels_drive_status_transitions() {
        let config = UpdateConfig::new("1.0.0").with_endpoint("stable", "https://example.com/u");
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
            let _ = checker
                .sender
                .send(UpdateEvent::Progress(UpdateStatus::downloading(
                    "2.0.0".into(),
                    50,
                    100,
                )));
        }
        app.update();
        assert_eq!(
            *app.world().resource::<UpdateStatus>(),
            UpdateStatus::downloading("2.0.0".into(), 50, 100)
        );

        {
            let mut query = app.world_mut().query::<&mut UpdateChecker>();
            let checker = query.single_mut(app.world_mut()).unwrap();
            let _ = checker
                .sender
                .send(UpdateEvent::Progress(UpdateStatus::installing(
                    "2.0.0".into(),
                )));
            let _ = checker
                .sender
                .send(UpdateEvent::Done(Ok(Some("2.0.0".into()))));
        }
        app.update();
        assert_eq!(
            *app.world().resource::<UpdateStatus>(),
            UpdateStatus::ready_to_restart("2.0.0".into())
        );
        let mut query = app.world_mut().query::<&UpdateChecker>();
        let checker = query.single(app.world()).unwrap();
        assert!(checker.done);
        assert!(!checker.in_flight);
    }

    #[test]
    fn failure_and_up_to_date_clear_in_flight_without_marking_done() {
        let config = UpdateConfig::new("1.0.0").with_endpoint("stable", "https://example.com/u");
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
            UpdateStatus::up_to_date()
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
            UpdateStatus::failed("network down".into())
        );
        let mut query = app.world_mut().query::<&UpdateChecker>();
        let checker = query.single(app.world()).unwrap();
        assert!(!checker.done);
        assert!(!checker.in_flight);
    }

    #[test]
    fn automatic_poll_arms_deadline_only_when_enabled() {
        let config = UpdateConfig::new("1.0.0")
            .with_endpoint("stable", "https://example.com/u")
            .with_initial_delay(Duration::from_secs(5));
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
        let config = UpdateConfig::new("1.0.0")
            .with_endpoint("stable", "https://example.com/stable")
            .with_endpoint("preview", "");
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
            UpdateStatus::unavailable()
        );
        let mut query = app.world_mut().query::<&UpdateChecker>();
        assert!(!query.single(app.world()).unwrap().done);
    }

    #[test]
    fn channel_change_during_in_flight_check_survives_install_completion() {
        let config = UpdateConfig::new("1.0.0")
            .with_endpoint("stable", "https://example.com/stable")
            .with_endpoint("preview", "");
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
            UpdateStatus::unavailable()
        );
        let mut query = app.world_mut().query::<&UpdateChecker>();
        let checker = query.single(app.world()).unwrap();
        assert!(!checker.done);
        assert_eq!(checker.channel.as_deref(), Some("preview"));
    }
}
