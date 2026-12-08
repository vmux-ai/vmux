use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_time::{Clock, Deadline, DeadlinePlugin, DeadlineReached, RetryBackoff};

use super::components::{
    Operation, OperationAdmitted, OperationError, OperationRetry, OperationRetryRequested,
    OperationRetryWaiting, OperationState, OperationTimeout, RetryDeadline, TimeoutDeadline,
};

pub(super) struct OperationRecoveryPlugin;

impl Plugin for OperationRecoveryPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<DeadlinePlugin<TimeoutDeadline>>() {
            app.add_plugins(DeadlinePlugin::<TimeoutDeadline>::default());
        }
        if !app.is_plugin_added::<DeadlinePlugin<RetryDeadline>>() {
            app.add_plugins(DeadlinePlugin::<RetryDeadline>::default());
        }
        app.add_observer(arm_timeout)
            .add_observer(clear_timeout)
            .add_observer(on_timeout)
            .add_observer(retry_requested)
            .add_observer(on_retry_due);
    }
}

fn arm_timeout(
    trigger: On<Insert<OperationTimeout>>,
    clock: Res<Clock>,
    operations: Query<
        (
            &OperationTimeout,
            &OperationState,
            Has<OperationRetryWaiting>,
        ),
        With<Operation>,
    >,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((timeout, state, waiting)) = operations.get(entity) else {
        return;
    };
    if !super::OperationStateOps(state).is_live() || waiting {
        commands
            .entity(entity)
            .try_remove::<Deadline<TimeoutDeadline>>();
        return;
    }
    commands
        .entity(entity)
        .try_insert(Deadline::<TimeoutDeadline>::after(&clock, timeout.duration));
}

fn clear_timeout(trigger: On<Remove<OperationTimeout>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .try_remove::<Deadline<TimeoutDeadline>>();
}

fn on_timeout(
    trigger: On<DeadlineReached<TimeoutDeadline>>,
    operations: Query<(&OperationState, Has<OperationRetryWaiting>), With<Operation>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((state, waiting)) = operations.get(entity) else {
        return;
    };
    if !super::OperationStateOps(state).is_live() || waiting {
        return;
    }
    commands.trigger(OperationRetryRequested::new(entity, "Operation timed out"));
}

type RetryEntries<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut OperationState,
        Option<&'static mut OperationRetry>,
        Option<&'static mut RetryBackoff<RetryDeadline>>,
        Has<OperationRetryWaiting>,
    ),
    With<Operation>,
>;

fn retry_requested(
    trigger: On<OperationRetryRequested>,
    clock: Res<Clock>,
    mut operations: RetryEntries,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok((mut state, retry, backoff, waiting)) = operations.get_mut(event.entity) else {
        return;
    };
    if !super::OperationStateOps(&state).is_live() || waiting {
        return;
    }
    let failure = OperationError::from_message(&event.error, "Operation failed");
    if let Some(mut retry) = retry {
        let mut tracker = match backoff {
            Some(existing) => *existing,
            None => RetryBackoff::<RetryDeadline>::new(retry.policy),
        };
        if vmux_time::RetryBackoffMut(&mut tracker)
            .record_failure(&clock)
            .is_some()
        {
            retry.attempts = tracker.attempts;
            *state = OperationState::Pending;
            commands
                .entity(event.entity)
                .try_insert((OperationRetryWaiting, failure, tracker))
                .try_remove::<(OperationAdmitted, Deadline<TimeoutDeadline>)>();
            return;
        }
    }
    *state = OperationState::Failed;
    commands
        .entity(event.entity)
        .try_insert(failure)
        .try_remove::<(
            OperationAdmitted,
            OperationRetryWaiting,
            Deadline<TimeoutDeadline>,
            RetryBackoff<RetryDeadline>,
        )>();
}

type RetryDueEntries<'w, 's> = Query<
    'w,
    's,
    (
        &'static OperationState,
        Option<&'static OperationTimeout>,
        Has<OperationRetryWaiting>,
    ),
    With<Operation>,
>;

fn on_retry_due(
    trigger: On<DeadlineReached<RetryDeadline>>,
    clock: Res<Clock>,
    operations: RetryDueEntries,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((state, timeout, waiting)) = operations.get(entity) else {
        return;
    };
    if *state != OperationState::Pending || !waiting {
        return;
    }
    let mut entry = commands.entity(entity);
    entry.try_remove::<(OperationRetryWaiting, OperationError)>();
    if let Some(timeout) = timeout {
        entry.try_insert(Deadline::<TimeoutDeadline>::after(&clock, timeout.duration));
    }
}
