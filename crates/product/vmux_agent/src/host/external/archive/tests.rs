use std::collections::HashMap;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::system::RunSystemOnce;
use vmux_contract::session::provider::{ArchiveRead, ArchiveWrite, Source};
use vmux_contract::session::{ArchiveState, ProviderKind, ProviderSessionId};
use vmux_ecs::EntityTarget;
use vmux_ecs::time::{Deadline, TimePlugin as EcsTimePlugin};
use vmux_job::{BlockingRuntime, BlockingTaskRunning, BlockingTaskSpawned, JobWake, Lane};
use vmux_session::provider::ProviderPlugin;
use vmux_test::{Driver, TempDir};

use super::refresh::ArchiveRefreshOutcome;
use super::write::{ArchiveRetryDeadline, ArchiveWriteOutcome, WriteAttempt, WriteInFlight};
use super::*;
use crate::host::external::{SourceBundle, SourceKind, SourcePaths};

fn archive_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        (
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            EcsTimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
        ),
        ProviderPlugin,
        ArchivePlugin,
    ));
    app
}

#[test]
fn busy_sqlite_retries_through_ecs_and_completes_once_after_unlock() {
    let directory = TempDir::new("vmux-acp-archive").unwrap();
    let database = directory.join("state_5.sqlite");
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, archived INTEGER, archived_at INTEGER, updated_at INTEGER); INSERT INTO threads VALUES ('busy', 0, NULL, 1); BEGIN EXCLUSIVE;").unwrap();
    let mut app = archive_app();
    app.world_mut().spawn(SourcePaths {
        codex: directory.path().to_path_buf(),
        claude: directory.join("claude"),
        vibe: directory.join("vibe"),
    });
    app.world_mut().write_message(ProviderArchiveWriteRequest {
        kind: ProviderKind("acp:codex".into()),
        id: ProviderSessionId("busy".into()),
        archived: true,
        revision: 51,
    });
    let deadline = Instant::now() + Duration::from_secs(4);
    let mut retried = false;
    let mut completions = Vec::new();
    while Instant::now() < deadline {
        app.update();
        if !retried
            && app
                .world_mut()
                .query_filtered::<Entity, With<Deadline<ArchiveRetryDeadline>>>()
                .iter(app.world())
                .next()
                .is_some()
        {
            assert!(completions.is_empty());
            connection.execute_batch("COMMIT;").unwrap();
            retried = true;
        }
        completions.extend(
            app.world_mut()
                .resource_mut::<Messages<ProviderArchiveCompleted>>()
                .drain(),
        );
        if !completions.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(2));
    }
    assert!(
        retried,
        "a held SQLite lock must produce an ECS retry before completion"
    );
    assert_eq!(completions.len(), 1);
    assert!(completions[0].success);
    assert_eq!(completions[0].revision, 51);
    assert_eq!(
        connection
            .query_row(
                "SELECT archived FROM threads WHERE id = 'busy'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
    app.update();
    assert!(
        Driver(&mut app)
            .drain_messages::<ProviderArchiveCompleted>()
            .is_empty()
    );
}

#[test]
fn source_despawn_retains_running_native_write_until_drain_and_reports_once() {
    let mut app = archive_app();
    let source = app
        .world_mut()
        .spawn(SourceBundle::from(SourceKind::Codex))
        .id();
    let (started_send, started) = mpsc::channel();
    let (release, released) = mpsc::channel();
    let operation = app
        .world_mut()
        .spawn((
            vmux_ecs::OperationBundle::try_new("provider archive")
                .unwrap()
                .running(),
            vmux_ecs::OperationRetained,
            EntityTarget::<Source>::new(source),
            ArchiveWrite {
                archived: true,
                revision: 77,
            },
            ProviderKind("acp:codex".into()),
            ProviderSessionId("held".into()),
            WriteAttempt { count: 1 },
            WriteInFlight,
        ))
        .id();
    app.world_mut()
        .run_system_once_with(
            move |In((started_send, released)): In<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
                  runtime: Res<BlockingRuntime>,
                  wake: Option<Res<JobWake>>,
                  mut commands: Commands| {
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        operation,
                        Lane::Short,
                        move |_| {
                            started_send.send(()).unwrap();
                            released.recv().unwrap();
                            ArchiveWriteOutcome(Some(Ok(ArchiveState::Archived(500))))
                        }
                    ))
                    .0
                );
            },
            (started_send, released),
        )
        .unwrap();
    let began = started.recv_timeout(Duration::from_secs(2));
    app.world_mut().entity_mut(source).despawn();
    app.update();
    let held = app
        .world()
        .get::<BlockingTaskRunning<ArchiveWriteOutcome>>(operation)
        .is_some();
    let early = Driver(&mut app)
        .drain_messages::<ProviderArchiveCompleted>()
        .len();
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut completions = Vec::new();
    while (app
        .world()
        .get::<BlockingTaskRunning<ArchiveWriteOutcome>>(operation)
        .is_some()
        || app.world().get::<ArchiveWriteOutcome>(operation).is_some())
        && Instant::now() < deadline
    {
        app.update();
        completions.extend(
            app.world_mut()
                .resource_mut::<Messages<ProviderArchiveCompleted>>()
                .drain(),
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert!(began.is_ok());
    assert!(held);
    assert_eq!(early, 0);
    assert_eq!(completions.len(), 1);
    assert!(!completions[0].success);
    assert_eq!(completions[0].revision, 77);
    assert!(
        app.world()
            .get::<BlockingTaskRunning<ArchiveWriteOutcome>>(operation)
            .is_none()
    );
    app.update();
    assert!(
        Driver(&mut app)
            .drain_messages::<ProviderArchiveCompleted>()
            .is_empty()
    );
}

#[test]
fn source_despawn_retains_native_archive_read_until_receipt_drain() {
    let mut app = archive_app();
    let source = app
        .world_mut()
        .spawn(SourceBundle::from(SourceKind::Codex))
        .id();
    let (release, released) = mpsc::channel();
    let operation = app
        .world_mut()
        .spawn((
            vmux_ecs::OperationBundle::try_new("provider archive read")
                .unwrap()
                .running(),
            vmux_ecs::OperationRetained,
            EntityTarget::<Source>::new(source),
            ArchiveRead { generation: 0 },
        ))
        .id();
    app.world_mut()
        .run_system_once_with(
            move |In(released): In<mpsc::Receiver<()>>,
                  runtime: Res<BlockingRuntime>,
                  wake: Option<Res<JobWake>>,
                  mut commands: Commands| {
                assert!(
                    BlockingTaskSpawned::from((
                        &*runtime,
                        wake.as_deref(),
                        &mut commands,
                        operation,
                        Lane::Short,
                        move |_| {
                            released.recv().unwrap();
                            ArchiveRefreshOutcome(Some(Ok(Some(HashMap::from([(
                                "held".to_string(),
                                ArchiveState::Archived(10),
                            )])))))
                        }
                    ))
                    .0
                );
            },
            released,
        )
        .unwrap();
    app.world_mut()
        .entity_mut(source)
        .insert(EntityTarget::<ArchiveRead>::new(operation));
    app.world_mut().entity_mut(source).despawn();
    app.update();
    let held = app
        .world()
        .get::<BlockingTaskRunning<ArchiveRefreshOutcome>>(operation)
        .is_some();
    release.send(()).unwrap();
    Driver(&mut app)
        .drive_until(Duration::from_secs(2), |world| {
            world
                .get::<BlockingTaskRunning<ArchiveRefreshOutcome>>(operation)
                .is_none()
                && world.get::<ArchiveRefreshOutcome>(operation).is_none()
        })
        .expect("native archive read did not drain");
    app.update();
    assert!(held);
    assert!(
        app.world()
            .get::<BlockingTaskRunning<ArchiveRefreshOutcome>>(operation)
            .is_none()
    );
    assert_eq!(
        app.world().get::<vmux_ecs::OperationState>(operation),
        Some(&vmux_ecs::OperationState::Canceled)
    );
    assert!(
        app.world()
            .get::<vmux_ecs::OperationRetained>(operation)
            .is_none()
    );
}

#[test]
fn removing_the_storage_owner_acknowledges_active_archive_writes() {
    for (state, expected) in [
        (vmux_ecs::OperationState::Pending, 1),
        (vmux_ecs::OperationState::Running, 1),
        (vmux_ecs::OperationState::Succeeded, 0),
    ] {
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                EcsTimePlugin,
                vmux_job::JobsPlugin,
            ),
            ProviderPlugin,
            ArchivePlugin,
        ));
        let source = app
            .world_mut()
            .spawn(SourceBundle::from(SourceKind::Codex))
            .id();
        app.world_mut().spawn((
            ArchiveWrite {
                archived: true,
                revision: 41,
            },
            ProviderKind("acp:codex".into()),
            ProviderSessionId("owned-write".into()),
            EntityTarget::<Source>::new(source),
            state,
        ));
        app.world_mut().entity_mut(source).remove::<Source>();
        let completed = app
            .world_mut()
            .resource_mut::<Messages<ProviderArchiveCompleted>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(completed.len(), expected);
        if let Some(result) = completed.first() {
            assert_eq!(result.kind.0, "acp:codex");
            assert_eq!(result.id.0, "owned-write");
            assert_eq!(result.revision, 41);
            assert!(!result.success);
        }
    }
}
