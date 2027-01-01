use std::thread;
use std::time::Duration;

use super::super::manager_fixture::ManagerFixture;
use super::*;
use vmux_ecs::time::ClockAdvanced;

#[test]
fn provider_stage_reversals_finish_superseded_work_and_keep_the_latest_selection() {
    let mut fixture = ManagerFixture::new();
    fixture.provider("provider", "Provider task");
    fixture.update();
    for stage in ["done", "in_review", "in_progress"] {
        fixture.input(SessionsStageChange {
            id: "acp:codex:provider".into(),
            stage: stage.into(),
            ..Default::default()
        });
    }
    fixture.app.world_mut().entity_mut(fixture.view).despawn();
    fixture.app.update();
    let stages = fixture
        .app
        .world_mut()
        .query_filtered::<&crate::Stage, With<crate::ProviderStage>>()
        .iter(fixture.app.world())
        .map(|stage| stage.0.0.as_str())
        .collect::<Vec<_>>();
    assert_eq!(stages, vec!["in_progress"]);
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, (With<StageOperation>, With<OperationRetained>)>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}

#[test]
fn failed_native_archive_is_not_success_and_rejects_an_unmatched_receipt_after_page_removal() {
    let mut fixture = ManagerFixture::new();
    let session = fixture.session("session", "Task", vmux_ecs::UnixMillis::now().0);
    fixture.app.world_mut().entity_mut(session).insert((
        ProviderKind("acp:codex".into()),
        ProviderSessionId("provider".into()),
    ));
    fixture.provider("provider", "Provider task");
    fixture.update();
    fixture.input(SessionsArchive {
        ids: vec!["session".into()],
        archived: true,
    });
    fixture.app.world_mut().entity_mut(fixture.view).despawn();
    fixture.app.update();
    let operation = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<ArchiveOperation>>()
        .single(fixture.app.world())
        .unwrap();
    let writes = fixture
        .app
        .world_mut()
        .resource_mut::<Messages<crate::ProviderArchiveWriteRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(writes.len(), 1);
    let request = &writes[0];
    fixture
        .app
        .world_mut()
        .write_message(crate::ProviderArchiveCompleted {
            kind: request.kind.clone(),
            id: request.id.clone(),
            archived: true,
            revision: request.revision + 1,
            success: true,
        });
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<OperationState>(operation),
        Some(&OperationState::Running)
    );
    fixture
        .app
        .world_mut()
        .write_message(crate::ProviderArchiveCompleted {
            kind: request.kind.clone(),
            id: request.id.clone(),
            archived: true,
            revision: request.revision,
            success: false,
        });
    let deadline = Instant::now() + Duration::from_secs(2);
    while fixture
        .app
        .world()
        .get::<OperationRetained>(operation)
        .is_some()
        && Instant::now() < deadline
    {
        fixture.app.update();
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        fixture.app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    assert!(
        fixture
            .app
            .world()
            .get::<OperationRetained>(operation)
            .is_none()
    );
}

#[test]
fn bulk_archive_removes_sessions_immediately_without_leaving_delay() {
    let mut fixture = ManagerFixture::new();
    let stale_at = vmux_ecs::UnixMillis::now().0 - 4 * 24 * 60 * 60 * 1_000;
    fixture.session("stale-1", "Stale 1", stale_at);
    fixture.session("stale-2", "Stale 2", stale_at);
    fixture.provider("stale-provider", "Stale provider");
    fixture.update();
    fixture.input(SessionsArchive {
        ids: vec![
            "stale-1".into(),
            "stale-2".into(),
            "acp:codex:stale-provider".into(),
        ],
        archived: true,
    });
    let state = fixture.update();
    assert!(state.leaving_ids.is_empty());
    assert_eq!(state.archived_count, 3);
    assert!(!state.visible_ids.contains("stale-1"));
    assert!(!state.visible_ids.contains("stale-2"));
    assert!(!state.visible_ids.contains("acp:codex:stale-provider"));
}

#[test]
fn cleanup_refuses_a_replacement_session_with_the_same_id() {
    let mut fixture = ManagerFixture::new();
    let original = fixture.session("session", "Original", vmux_ecs::UnixMillis::now().0);
    fixture.update();
    fixture.input(SessionsCleanup {
        ids: vec!["session".into()],
    });
    fixture.app.world_mut().entity_mut(original).despawn();
    let replacement = fixture.session("session", "Replacement", vmux_ecs::UnixMillis::now().0);
    fixture.app.update();
    assert!(fixture.app.world().get_entity(replacement).is_ok());
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, (With<CleanupOperation>, With<OperationRetained>)>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}

#[test]
fn local_stage_reversals_preserve_acceptance_order_and_finish_all_work() {
    let mut fixture = ManagerFixture::new();
    let session = fixture.session("session", "Task", vmux_ecs::UnixMillis::now().0);
    fixture.update();
    for stage in ["done", "in_review", "in_progress"] {
        fixture.input(SessionsStageChange {
            id: "session".into(),
            stage: stage.into(),
            ..Default::default()
        });
    }
    fixture.app.world_mut().entity_mut(fixture.view).despawn();
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<crate::Stage>(session)
            .unwrap()
            .0
            .0,
        "in_progress"
    );
    let retained = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, (With<StageOperation>, With<OperationRetained>)>()
        .iter(fixture.app.world())
        .count();
    assert_eq!(retained, 0);
}

#[test]
fn repeated_stage_intent_commits_once_after_requester_removal() {
    let mut fixture = ManagerFixture::new();
    let session = fixture.session("session", "Task", vmux_ecs::UnixMillis::now().0);
    fixture.update();
    for _ in 0..2 {
        fixture.input(SessionsStageChange {
            id: "session".into(),
            kind: "spoofed".into(),
            sid: "elsewhere".into(),
            stage: "done".into(),
        });
    }
    fixture.app.world_mut().entity_mut(fixture.view).despawn();
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<crate::Stage>(session)
            .unwrap()
            .0
            .0,
        "done"
    );
    let records = fixture
        .app
        .world_mut()
        .query::<(&crate::mutation::Mutation, &ChildOf)>()
        .iter(fixture.app.world())
        .filter(|(mutation, owner)| {
            owner.parent() == session && mutation.kind == crate::mutation::MutationKind::ChangeStage
        })
        .count();
    assert_eq!(records, 1);
}

#[test]
fn unknown_stage_and_replaced_profile_refuse_mutation() {
    let mut fixture = ManagerFixture::new();
    let session = fixture.session("session", "Task", vmux_ecs::UnixMillis::now().0);
    fixture.update();
    fixture.input(SessionsStageChange {
        id: "session".into(),
        stage: "unknown".into(),
        ..Default::default()
    });
    fixture.app.update();
    let profile = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<vmux_profile::ActiveProfile>>()
        .single(fixture.app.world())
        .unwrap();
    fixture
        .app
        .world_mut()
        .entity_mut(profile)
        .insert(vmux_profile::ActiveProfile(vmux_profile::Profile::named(
            "replacement",
        )));
    fixture.input(SessionsStageChange {
        id: "session".into(),
        stage: "done".into(),
        ..Default::default()
    });
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<crate::Stage>(session)
            .unwrap()
            .0
            .0,
        "in_progress"
    );
}

#[test]
fn delete_and_restore_use_durable_tombstones_after_the_manager_reopens() {
    let mut fixture = ManagerFixture::new();
    let session = fixture.session("session", "Task", vmux_ecs::UnixMillis::now().0);
    fixture.app.world_mut().entity_mut(session).insert((
        ProviderKind("acp:codex".into()),
        ProviderSessionId("provider".into()),
    ));
    fixture.update();
    fixture.input(SessionsCleanup {
        ids: vec!["session".into(), "session".into()],
    });
    fixture.app.world_mut().entity_mut(fixture.view).despawn();
    let deadline = Instant::now() + Duration::from_secs(3);
    while fixture.app.world().get_entity(session).is_ok() && Instant::now() < deadline {
        fixture.app.update();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(fixture.app.world().get_entity(session).is_err());
    fixture.view = fixture
        .app
        .world_mut()
        .spawn(super::super::catalog::SessionManagerView)
        .id();
    fixture.app.update();
    let targets = fixture.app.world_mut().query_filtered::<(&ProviderKind,&ProviderSessionId),With<crate::ProviderSessionTombstone>>().iter(fixture.app.world()).map(|(kind,id)|crate::event::ProviderSessionTarget { kind:kind.0.clone(),sid:id.0.clone() }).collect::<Vec<_>>();
    assert_eq!(
        targets,
        vec![crate::event::ProviderSessionTarget {
            kind: "acp:codex".into(),
            sid: "provider".into()
        }]
    );
    fixture.input(SessionsRestoreDeleted { sessions: targets });
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<crate::ProviderSessionTombstone>>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}

#[test]
fn single_archive_leaving_state_expires_on_fake_clock() {
    let mut fixture = ManagerFixture::new();
    let clock = Clock::from(0);
    fixture.app.insert_resource(clock.clone());
    let _session = fixture.session("session", "Task", vmux_ecs::UnixMillis::now().0);
    fixture.update();
    fixture.input(SessionsArchive {
        ids: vec!["session".into()],
        archived: true,
    });
    fixture.app.update();
    let operation = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<ArchiveOperation>>()
        .single(fixture.app.world())
        .unwrap();
    assert!(
        fixture
            .app
            .world()
            .get::<PresentationExpired>(operation)
            .is_none()
    );
    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(200)));
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<PresentationExpired>(operation)
            .is_some()
    );
}
