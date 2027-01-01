use vmux_time::{ClockAdvanced, DeadlineScheduler};

use super::*;

#[test]
fn retained_operation_survives_expiry_until_its_work_is_released() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, OperationPlugin));
    let entity = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("test.write").unwrap(),
            OperationRetained,
        ))
        .id();
    let child = app.world_mut().spawn(ChildOf(entity)).id();
    app.world_mut()
        .entity_mut(entity)
        .insert(OperationState::Canceled);
    app.update();
    let deadline = Instant::now() - Duration::from_secs(1);
    app.world_mut()
        .entity_mut(entity)
        .insert(OperationExpiresAt(deadline));
    app.world_mut()
        .query::<&mut OperationExpiry>()
        .single_mut(app.world_mut())
        .unwrap()
        .0 = Some(deadline);
    app.update();
    assert!(app.world().get_entity(entity).is_ok());
    assert!(app.world().get_entity(child).is_ok());
    app.world_mut()
        .entity_mut(entity)
        .remove::<OperationRetained>();
    app.update();
    assert!(app.world().get_entity(entity).is_err());
    assert!(app.world().get_entity(child).is_err());
}

#[test]
fn completed_work_keeps_its_result_and_late_completion_cannot_revive_cancellation() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, OperationPlugin));
    let failed = app
        .world_mut()
        .spawn(OperationBundle::try_new("test.write").unwrap())
        .id();
    let canceled = app
        .world_mut()
        .spawn(OperationBundle::try_new("test.cancel").unwrap())
        .id();
    app.world_mut()
        .entity_mut(canceled)
        .insert(OperationState::Canceled);
    app.world_mut().trigger(OperationCompleted {
        entity: failed,
        result: Err("disk full".into()),
    });
    app.world_mut().trigger(OperationCompleted {
        entity: canceled,
        result: Ok(()),
    });
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(failed),
        Some(&OperationState::Failed)
    );
    assert_eq!(
        app.world()
            .get::<OperationError>(failed)
            .unwrap()
            .0
            .as_str(),
        "disk full"
    );
    assert_eq!(
        app.world().get::<OperationState>(canceled),
        Some(&OperationState::Canceled)
    );
    assert!(app.world().get::<OperationExpiresAt>(failed).is_some());
}

#[test]
fn cleanup_retains_live_work_and_releases_expired_results() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, OperationPlugin));
    let target = app.world_mut().spawn_empty().id();
    let completed = app
        .world_mut()
        .spawn((
            Operation,
            OperationState::Succeeded,
            OperationTarget::new(target),
        ))
        .id();
    let running = app
        .world_mut()
        .spawn((Operation, OperationState::Running))
        .id();
    app.update();
    assert!(app.world().get_entity(completed).is_ok());

    let past = Instant::now() - Duration::from_secs(1);
    app.world_mut()
        .entity_mut(completed)
        .insert(OperationExpiresAt(past));
    app.world_mut()
        .query::<&mut OperationExpiry>()
        .single_mut(app.world_mut())
        .unwrap()
        .0 = Some(past);
    app.update();

    assert!(app.world().get_entity(completed).is_err());
    assert!(app.world().get_entity(running).is_ok());
    assert!(
        app.world()
            .get::<TargetedOperations>(target)
            .is_none_or(|operations| operations.is_empty())
    );
}

#[test]
fn resumed_work_cannot_be_removed_by_its_previous_expiry() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, OperationPlugin));
    let operation = app
        .world_mut()
        .spawn((Operation, OperationState::Failed))
        .id();
    app.update();
    let past = Instant::now() - Duration::from_secs(1);
    app.world_mut()
        .entity_mut(operation)
        .insert((OperationState::Running, OperationExpiresAt(past)));
    app.world_mut()
        .query::<&mut OperationExpiry>()
        .single_mut(app.world_mut())
        .unwrap()
        .0 = Some(past);
    app.update();
    assert!(app.world().get_entity(operation).is_ok());
    assert!(app.world().get::<OperationExpiresAt>(operation).is_none());
}

#[test]
fn serialize_per_target_admits_strict_fifo_even_after_despawn_and_runs_targets_independently() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, OperationPlugin));
    let target_a = app.world_mut().spawn_empty().id();
    let target_b = app.world_mut().spawn_empty().id();
    let a1 = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("work").unwrap(),
            OperationTarget::new(target_a),
            OperationPolicy::SerializePerTarget,
        ))
        .id();
    let a2 = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("work").unwrap(),
            OperationTarget::new(target_a),
            OperationPolicy::SerializePerTarget,
        ))
        .id();
    let a3 = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("work").unwrap(),
            OperationTarget::new(target_a),
            OperationPolicy::SerializePerTarget,
        ))
        .id();
    let b1 = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("work").unwrap(),
            OperationTarget::new(target_b),
            OperationPolicy::SerializePerTarget,
        ))
        .id();

    app.update();
    assert_eq!(
        app.world().get::<OperationState>(a1),
        Some(&OperationState::Running)
    );
    assert!(app.world().get::<OperationAdmitted>(a1).is_some());
    assert_eq!(
        app.world().get::<OperationState>(a2),
        Some(&OperationState::Pending)
    );
    assert!(app.world().get::<OperationAdmitted>(a2).is_none());
    assert_eq!(
        app.world().get::<OperationState>(a3),
        Some(&OperationState::Pending)
    );
    assert_eq!(
        app.world().get::<OperationState>(b1),
        Some(&OperationState::Running)
    );
    assert!(app.world().get::<OperationAdmitted>(b1).is_some());

    app.world_mut().despawn(a1);
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(a2),
        Some(&OperationState::Running)
    );
    assert!(app.world().get::<OperationAdmitted>(a2).is_some());
    assert_eq!(
        app.world().get::<OperationState>(a3),
        Some(&OperationState::Pending)
    );

    app.world_mut().trigger(OperationCompleted {
        entity: a2,
        result: Ok(()),
    });
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(a2),
        Some(&OperationState::Succeeded)
    );
    assert!(app.world().get::<OperationAdmitted>(a2).is_none());
    assert_eq!(
        app.world().get::<OperationState>(a3),
        Some(&OperationState::Running)
    );
    assert!(app.world().get::<OperationAdmitted>(a3).is_some());
}

#[test]
fn supersede_previous_cancels_older_same_target_and_kind_only() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, OperationPlugin));
    let target_a = app.world_mut().spawn_empty().id();
    let target_b = app.world_mut().spawn_empty().id();
    let running = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("sync").unwrap().running(),
            OperationTarget::new(target_a),
            OperationPolicy::SupersedePrevious,
        ))
        .id();
    let other_kind = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("fetch").unwrap().running(),
            OperationTarget::new(target_a),
            OperationPolicy::SupersedePrevious,
        ))
        .id();
    let other_target = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("sync").unwrap().running(),
            OperationTarget::new(target_b),
            OperationPolicy::SupersedePrevious,
        ))
        .id();

    let replacement = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("sync").unwrap(),
            OperationTarget::new(target_a),
            OperationPolicy::SupersedePrevious,
        ))
        .id();

    assert_eq!(
        app.world().get::<OperationState>(running),
        Some(&OperationState::Canceled)
    );
    assert_eq!(
        app.world().get::<OperationState>(replacement),
        Some(&OperationState::Pending)
    );
    assert_eq!(
        app.world().get::<OperationState>(other_kind),
        Some(&OperationState::Running)
    );
    assert_eq!(
        app.world().get::<OperationState>(other_target),
        Some(&OperationState::Running)
    );

    let late_target = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("sync").unwrap(),
            OperationPolicy::SupersedePrevious,
        ))
        .id();
    app.world_mut()
        .entity_mut(late_target)
        .insert(OperationTarget::new(target_a));
    assert_eq!(
        app.world().get::<OperationState>(replacement),
        Some(&OperationState::Canceled)
    );
    assert_eq!(
        app.world().get::<OperationState>(late_target),
        Some(&OperationState::Pending)
    );
}

#[test]
fn timeout_fails_expired_operations_and_cleans_up_early_completions() {
    let clock = Clock::from(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins((TimePlugin, OperationPlugin));

    let timed_out = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("slow").unwrap().running(),
            OperationTimeout {
                duration: Duration::from_secs(5),
            },
        ))
        .id();
    let finished_early = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("fast").unwrap().running(),
            OperationTimeout {
                duration: Duration::from_secs(5),
            },
        ))
        .id();
    assert_eq!(
        usize::from(
            &app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<DeadlineScheduler>())
                .expect("deadline scheduler")
                .0
        ),
        2
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(2)));
    app.world_mut().trigger(OperationCompleted {
        entity: finished_early,
        result: Ok(()),
    });
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(finished_early),
        Some(&OperationState::Succeeded)
    );
    assert_eq!(
        app.world().get::<OperationState>(timed_out),
        Some(&OperationState::Running)
    );
    assert_eq!(
        usize::from(
            &app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<DeadlineScheduler>())
                .expect("deadline scheduler")
                .0
        ),
        1
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(3)));
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(timed_out),
        Some(&OperationState::Failed)
    );
    assert_eq!(
        app.world()
            .get::<OperationError>(timed_out)
            .unwrap()
            .0
            .as_str(),
        "Operation timed out"
    );
    assert_eq!(
        usize::from(
            &app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<DeadlineScheduler>())
                .expect("deadline scheduler")
                .0
        ),
        0
    );
}

#[test]
fn retry_reschedules_with_exponential_backoff_and_fails_when_exhausted() {
    let clock = Clock::from(2_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins((TimePlugin, OperationPlugin));

    let target = app.world_mut().spawn_empty().id();
    let operation = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("upload").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SerializePerTarget,
            OperationTimeout {
                duration: Duration::from_secs(10),
            },
            OperationRetry {
                policy: vmux_time::BackoffPolicy {
                    max_attempts: Some(2),
                    ..vmux_time::BackoffPolicy::from((
                        Duration::from_secs(1),
                        Duration::from_secs(4),
                    ))
                },
                attempts: 0,
            },
        ))
        .id();
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Running)
    );
    assert!(app.world().get::<OperationAdmitted>(operation).is_some());

    app.world_mut().trigger(OperationRetryRequested {
        entity: operation,
        error: "temporary 503".to_string(),
    });
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Pending)
    );
    assert!(app.world().get::<OperationAdmitted>(operation).is_none());
    assert!(
        app.world()
            .get::<OperationRetryWaiting>(operation)
            .is_some()
    );
    assert_eq!(
        app.world()
            .get::<OperationRetry>(operation)
            .unwrap()
            .attempts,
        1
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(999)));
    app.update();
    assert!(
        app.world()
            .get::<OperationRetryWaiting>(operation)
            .is_some()
    );
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Pending)
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(1)));
    app.update();
    assert!(
        app.world()
            .get::<OperationRetryWaiting>(operation)
            .is_none()
    );
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Running)
    );
    assert!(app.world().get::<OperationAdmitted>(operation).is_some());
    assert!(app.world().get::<OperationError>(operation).is_none());

    app.world_mut().trigger(OperationRetryRequested {
        entity: operation,
        error: "still 503".to_string(),
    });
    app.update();
    assert_eq!(
        app.world()
            .get::<OperationRetry>(operation)
            .unwrap()
            .attempts,
        2
    );
    assert!(
        app.world()
            .get::<OperationRetryWaiting>(operation)
            .is_some()
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert!(
        app.world()
            .get::<OperationRetryWaiting>(operation)
            .is_some()
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert!(
        app.world()
            .get::<OperationRetryWaiting>(operation)
            .is_none()
    );
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Running)
    );

    app.world_mut().trigger(OperationRetryRequested {
        entity: operation,
        error: "final 503".to_string(),
    });
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    assert_eq!(
        app.world()
            .get::<OperationError>(operation)
            .unwrap()
            .0
            .as_str(),
        "final 503"
    );
    assert!(
        app.world()
            .get::<OperationRetryWaiting>(operation)
            .is_none()
    );
    assert_eq!(
        usize::from(
            &app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<DeadlineScheduler>())
                .expect("deadline scheduler")
                .0
        ),
        0
    );
}

#[test]
fn target_despawn_cancels_policy_operations_and_preserves_unmanaged_operations() {
    let clock = Clock::from(3_000);
    let mut app = App::new();
    app.insert_resource(clock)
        .add_plugins((TimePlugin, OperationPlugin));

    let target = app.world_mut().spawn_empty().id();
    let managed = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("managed").unwrap(),
            OperationTarget::new(target),
            OperationPolicy::SerializePerTarget,
            OperationTimeout {
                duration: Duration::from_secs(10),
            },
        ))
        .id();
    let unmanaged = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("cleanup").unwrap().running(),
            OperationTarget::new(target),
        ))
        .id();
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(managed),
        Some(&OperationState::Running)
    );
    assert_eq!(
        usize::from(
            &app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<DeadlineScheduler>())
                .expect("deadline scheduler")
                .0
        ),
        1
    );

    app.world_mut().despawn(target);
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(managed),
        Some(&OperationState::Canceled)
    );
    assert!(app.world().get::<OperationAdmitted>(managed).is_none());
    assert_eq!(
        usize::from(
            &app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<DeadlineScheduler>())
                .expect("deadline scheduler")
                .0
        ),
        0
    );
    assert_eq!(
        app.world().get::<OperationState>(unmanaged),
        Some(&OperationState::Running)
    );
}

#[test]
fn canceled_retry_backoff_cannot_revive_and_older_supersede_does_not_cancel_newer_unmanaged() {
    let clock = Clock::from(4_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins((TimePlugin, OperationPlugin));

    let target = app.world_mut().spawn_empty().id();
    let older = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("sync").unwrap().running(),
            OperationTarget::new(target),
            OperationPolicy::SupersedePrevious,
        ))
        .id();
    let newer_unmanaged = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("sync").unwrap().running(),
            OperationTarget::new(target),
        ))
        .id();
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(older),
        Some(&OperationState::Running)
    );
    assert_eq!(
        app.world().get::<OperationState>(newer_unmanaged),
        Some(&OperationState::Running)
    );

    let retried = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("push").unwrap().running(),
            OperationRetry {
                policy: vmux_time::BackoffPolicy {
                    max_attempts: Some(3),
                    ..vmux_time::BackoffPolicy::from((
                        Duration::from_secs(2),
                        Duration::from_secs(8),
                    ))
                },
                attempts: 0,
            },
        ))
        .id();
    app.world_mut().trigger(OperationRetryRequested {
        entity: retried,
        error: "temporary".to_string(),
    });
    app.update();
    assert!(app.world().get::<OperationRetryWaiting>(retried).is_some());

    app.world_mut()
        .entity_mut(retried)
        .insert(OperationState::Canceled);
    app.update();
    assert!(app.world().get::<OperationRetryWaiting>(retried).is_none());
    assert_eq!(
        usize::from(
            &app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<DeadlineScheduler>())
                .expect("deadline scheduler")
                .0
        ),
        0
    );

    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(5)));
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(retried),
        Some(&OperationState::Canceled)
    );
}

#[test]
fn named_operation_and_completed_helpers_drive_success_and_failure() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, OperationPlugin));
    let target = app.world_mut().spawn_empty().id();
    let ok_op = app
        .world_mut()
        .spawn(OperationBundle::named("demo.ok").running().target(target))
        .id();
    let err_op = app
        .world_mut()
        .spawn(OperationBundle::named("demo.err").retained())
        .id();
    assert_eq!(
        app.world().get::<OperationKind>(ok_op).map(AsRef::as_ref),
        Some("demo.ok")
    );
    assert_eq!(
        app.world()
            .get::<OperationTarget>(ok_op)
            .map(OperationTarget::entity),
        Some(target)
    );
    assert!(app.world().get::<OperationRetained>(err_op).is_some());

    app.world_mut().trigger(OperationCompleted::ok(ok_op));
    app.world_mut()
        .trigger(OperationCompleted::err(err_op, "disk full"));
    app.update();

    assert_eq!(
        app.world().get::<OperationState>(ok_op),
        Some(&OperationState::Succeeded)
    );
    assert_eq!(
        app.world().get::<OperationState>(err_op),
        Some(&OperationState::Failed)
    );
    assert_eq!(
        app.world()
            .get::<OperationError>(err_op)
            .map(|error| error.0.as_str()),
        Some("disk full")
    );
}

#[test]
#[should_panic(expected = "operation kind must not be empty")]
fn named_operation_rejects_blank_kind() {
    let _ = OperationBundle::named("   ");
}
