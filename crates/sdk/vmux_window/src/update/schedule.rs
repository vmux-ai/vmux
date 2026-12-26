use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::CheckUpdatesRequest;
use vmux_ecs::channel::{AsyncChannel, ChannelSender};
use vmux_ecs::time::{Clock, Deadline, DeadlineReached};

use super::{
    PendingManifestCheck, UpdateChecker, UpdateConfig, UpdatePhase, UpdatePolicy,
    UpdatePollDeadline, UpdateSet, UpdateStatus,
};

pub(super) struct SchedulePlugin;

impl Plugin for SchedulePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(on_poll_deadline)
            .add_systems(Startup, spawn_checker)
            .add_systems(Update, apply_progress.in_set(UpdateSet::Progress))
            .add_systems(Update, check.in_set(UpdateSet::Schedule));
    }
}

#[derive(SystemParam)]
pub(super) struct UpdateSchedule<'w, 's> {
    config: Single<'w, 's, &'static UpdateConfig>,
    policy: Single<'w, 's, &'static UpdatePolicy>,
    clock: Res<'w, Clock>,
    status: Single<'w, 's, &'static mut UpdateStatus>,
}

impl UpdateSchedule<'_, '_> {
    pub(super) fn progress_step(downloaded: u64, total: u64, last_marker: u64) -> Option<u64> {
        let marker = match downloaded.saturating_mul(100).checked_div(total) {
            Some(pct) => pct.min(100),
            None => downloaded / (512 * 1024),
        };
        (marker > last_marker).then_some(marker)
    }

    fn endpoint(&self, channel: &str) -> Option<&str> {
        self.config
            .endpoints
            .get(channel)
            .map(String::as_str)
            .filter(|endpoint| !endpoint.is_empty())
    }

    pub(super) fn should_start(
        manual_requested: bool,
        auto_check: bool,
        automatic_due: bool,
        channel_changed: bool,
    ) -> bool {
        manual_requested || channel_changed || (auto_check && automatic_due)
    }

    fn disarm(
        entity: Entity,
        checker: &mut UpdateChecker,
        has_deadline: bool,
        commands: &mut Commands,
    ) {
        if has_deadline {
            commands
                .entity(entity)
                .remove::<Deadline<UpdatePollDeadline>>();
        }
        checker.poll_due = false;
    }
}

fn spawn_checker(mut commands: Commands, config: Single<&UpdateConfig>) {
    let (sender, channel) = ChannelSender::unbounded();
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
            pending_manual: None,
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
    checker: Single<&AsyncChannel<UpdateStatus>, With<UpdateChecker>>,
    mut status: Single<&mut UpdateStatus>,
) {
    for progress in checker.drain() {
        **status = progress;
    }
}

fn check(
    checker: Single<(
        Entity,
        &mut UpdateChecker,
        Option<&Deadline<UpdatePollDeadline>>,
    )>,
    mut schedule: UpdateSchedule,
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
    let has_deadline = deadline.is_some();
    if checker.in_flight {
        if manual_requested {
            let (prev_force, prev_channel) = checker.pending_manual.take().unwrap_or((false, None));
            checker.pending_manual =
                Some((prev_force || force, requested_channel.or(prev_channel)));
        }
        UpdateSchedule::disarm(entity, &mut checker, has_deadline, &mut commands);
        return;
    }
    if let Some((pending_force, pending_channel)) = checker.pending_manual.take() {
        manual_requested = true;
        force |= pending_force;
        requested_channel = requested_channel.or(pending_channel);
    }
    let channel_changed = checker
        .channel
        .as_deref()
        .is_some_and(|channel| channel != schedule.policy.active_channel);
    if channel_changed || force {
        checker.done = false;
    }
    if checker.channel.is_none() || channel_changed {
        checker.channel = Some(schedule.policy.active_channel.clone());
    }
    if checker.done {
        UpdateSchedule::disarm(entity, &mut checker, has_deadline, &mut commands);
        return;
    }
    let target_channel = requested_channel
        .as_deref()
        .unwrap_or(schedule.policy.active_channel.as_str());
    let Some(endpoint) = schedule.endpoint(target_channel).map(str::to_owned) else {
        UpdateSchedule::disarm(entity, &mut checker, has_deadline, &mut commands);
        if schedule.status.phase != UpdatePhase::Unavailable {
            **schedule.status = UpdateStatus::unavailable();
        }
        return;
    };
    if requested_channel.is_none() && schedule.status.phase == UpdatePhase::Unavailable {
        **schedule.status = UpdateStatus::default();
    }
    let automatic_due = schedule.policy.auto_check && checker.poll_due;
    if !schedule.policy.auto_check {
        UpdateSchedule::disarm(entity, &mut checker, has_deadline, &mut commands);
    }
    if !UpdateSchedule::should_start(
        manual_requested,
        schedule.policy.auto_check,
        automatic_due,
        channel_changed,
    ) {
        if schedule.policy.auto_check && !has_deadline {
            commands
                .entity(entity)
                .insert(Deadline::<UpdatePollDeadline>::after(
                    &schedule.clock,
                    checker.next_poll_delay,
                ));
        }
        return;
    }
    UpdateSchedule::disarm(entity, &mut checker, has_deadline, &mut commands);
    checker.next_poll_delay = schedule.config.poll_interval;
    checker.in_flight = true;
    **schedule.status = UpdateStatus::checking();
    commands.entity(entity).insert(PendingManifestCheck {
        current_version: schedule.config.current_version.clone(),
        endpoint,
        pubkey: schedule.config.pubkey.clone(),
    });
}
