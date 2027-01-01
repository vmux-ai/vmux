use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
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
    config: Single<&UpdateConfig>,
    policy: Single<&UpdatePolicy>,
    clock: Res<Clock>,
    mut status: Single<&mut UpdateStatus>,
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
    let disarm = |checker: &mut UpdateChecker, commands: &mut Commands| {
        if has_deadline {
            commands
                .entity(entity)
                .remove::<Deadline<UpdatePollDeadline>>();
        }
        checker.poll_due = false;
    };
    if checker.in_flight {
        if manual_requested {
            let (prev_force, prev_channel) = checker.pending_manual.take().unwrap_or((false, None));
            checker.pending_manual =
                Some((prev_force || force, requested_channel.or(prev_channel)));
        }
        disarm(&mut checker, &mut commands);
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
        .is_some_and(|channel| channel != policy.active_channel);
    if channel_changed || force {
        checker.done = false;
    }
    if checker.channel.is_none() || channel_changed {
        checker.channel = Some(policy.active_channel.clone());
    }
    if checker.done {
        disarm(&mut checker, &mut commands);
        return;
    }
    let target_channel = requested_channel
        .as_deref()
        .unwrap_or(policy.active_channel.as_str());
    let Some(endpoint) = config
        .endpoints
        .get(target_channel)
        .filter(|endpoint| !endpoint.is_empty())
        .cloned()
    else {
        disarm(&mut checker, &mut commands);
        if status.phase != UpdatePhase::Unavailable {
            **status = UpdateStatus {
                phase: UpdatePhase::Unavailable,
                ..Default::default()
            };
        }
        return;
    };
    if requested_channel.is_none() && status.phase == UpdatePhase::Unavailable {
        **status = UpdateStatus::default();
    }
    let automatic_due = policy.auto_check && checker.poll_due;
    if !policy.auto_check {
        disarm(&mut checker, &mut commands);
    }
    if !(manual_requested || channel_changed || (policy.auto_check && automatic_due)) {
        if policy.auto_check && !has_deadline {
            commands
                .entity(entity)
                .insert(Deadline::<UpdatePollDeadline>::from((
                    &*clock,
                    checker.next_poll_delay,
                )));
        }
        return;
    }
    disarm(&mut checker, &mut commands);
    checker.next_poll_delay = config.poll_interval;
    checker.in_flight = true;
    **status = UpdateStatus {
        phase: UpdatePhase::Checking,
        ..Default::default()
    };
    commands.entity(entity).insert(PendingManifestCheck {
        current_version: config.current_version.clone(),
        endpoint,
        pubkey: config.pubkey.clone(),
    });
}
