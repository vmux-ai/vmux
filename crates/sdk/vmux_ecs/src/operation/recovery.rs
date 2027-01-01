use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_time::{Clock, Deadline, DeadlineReached, RetryBackoff};

use crate::CascadeRemovePlugin;
use crate::time::DeadlinePlugin;

use super::components::{
    Operation, OperationAdmitted, OperationError, OperationRetry, OperationRetryRequested,
    OperationRetryWaiting, OperationState, OperationTimeout, RetryDeadline, TimeoutDeadline,
};

pub(super) struct OperationRecoveryPlugin;

impl Plugin for OperationRecoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<TimeoutDeadline>::default(),
            DeadlinePlugin::<RetryDeadline>::default(),
            CascadeRemovePlugin::<OperationTimeout, Deadline<TimeoutDeadline>>::default(),
        ))
        .add_observer(arm_timeout)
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
    if !matches!(state, OperationState::Pending | OperationState::Running) || waiting {
        commands
            .entity(entity)
            .try_remove::<Deadline<TimeoutDeadline>>();
        return;
    }
    commands
        .entity(entity)
        .try_insert(Deadline::<TimeoutDeadline>::from((
            &*clock,
            timeout.duration,
        )));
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
    if !matches!(state, OperationState::Pending | OperationState::Running) || waiting {
        return;
    }
    commands.trigger(OperationRetryRequested {
        entity,
        error: "Operation timed out".to_string(),
    });
}

fn retry_requested(
    trigger: On<OperationRetryRequested>,
    clock: Res<Clock>,
    mut operations: Query<
        (
            &mut OperationState,
            Option<&mut OperationRetry>,
            Option<&mut RetryBackoff<RetryDeadline>>,
            Has<OperationRetryWaiting>,
        ),
        With<Operation>,
    >,
    mut commands: Commands,
) {
    let event = trigger.event();
    let Ok((mut state, retry, backoff, waiting)) = operations.get_mut(event.entity) else {
        return;
    };
    if !matches!(*state, OperationState::Pending | OperationState::Running) || waiting {
        return;
    }
    let message = if event.error.trim().is_empty() {
        "Operation failed"
    } else {
        event.error.as_str()
    };
    let failure = OperationError(message.to_string());
    if let Some(mut retry) = retry {
        let tracker = RetryBackoff::<RetryDeadline>::from((
            match backoff {
                Some(existing) => *existing,
                None => RetryBackoff::<RetryDeadline>::from(retry.policy),
            },
            &*clock,
        ));
        if tracker.next_retry.is_some() {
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

fn on_retry_due(
    trigger: On<DeadlineReached<RetryDeadline>>,
    clock: Res<Clock>,
    operations: Query<
        (
            &OperationState,
            Option<&OperationTimeout>,
            Has<OperationRetryWaiting>,
        ),
        With<Operation>,
    >,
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
        entry.try_insert(Deadline::<TimeoutDeadline>::from((
            &*clock,
            timeout.duration,
        )));
    }
}
