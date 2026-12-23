use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_job::JobPlugin;
use vmux_session::provider::Source;
use vmux_session::{ProviderArchiveCompleted, ProviderArchiveWriteRequest};

use super::codex::{CodexArchiveReadJob, CodexArchiveWriteJob};
use super::{SourceKind, SourcePaths};

mod refresh;
mod write;

pub(super) struct ArchivePlugin;

impl bevy_app::prelude::Plugin for ArchivePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ProviderArchiveWriteRequest>()
            .add_message::<ProviderArchiveCompleted>()
            .add_plugins((
                JobPlugin::<(CodexArchiveReadJob, CodexArchiveWriteJob)>::default(),
                write::WritePlugin,
                refresh::RefreshPlugin,
            ));
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct RefreshRequested;

#[derive(bevy_ecs::system::SystemParam)]
struct StorageReads<'w, 's> {
    paths: Option<Single<'w, 's, &'static SourcePaths>>,
    sources: Query<'w, 's, (Entity, &'static SourceKind), With<Source>>,
    profile: vmux_ecs::profile::CurrentProfile<'w, 's>,
}

impl StorageReads<'_, '_> {
    fn paths(&self) -> Option<SourcePaths> {
        self.paths
            .as_ref()
            .map(|paths| (***paths).clone())
            .or_else(SourcePaths::current)
    }

    fn source(&self, requested: SourceKind) -> Option<Entity> {
        self.sources
            .iter()
            .find_map(|(entity, kind)| (*kind == requested).then_some(entity))
    }

    fn context(&self) -> vmux_session::provider::NativeContext {
        vmux_session::provider::NativeContext::capture(
            self.profile.entity(),
            self.profile.profile(),
            self.profile.paths(),
        )
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct ContextReads<'w, 's> {
    sources: Query<'w, 's, (), With<Source>>,
    contexts: Query<'w, 's, Option<&'static vmux_session::provider::NativeContext>>,
    profile: vmux_ecs::profile::CurrentProfile<'w, 's>,
}

impl ContextReads<'_, '_> {
    fn matches(&self, operation: Entity, source: Entity) -> bool {
        self.sources.contains(source)
            && self
                .contexts
                .get(operation)
                .ok()
                .flatten()
                .is_none_or(|context| {
                    *context
                        == vmux_session::provider::NativeContext::capture(
                            self.profile.entity(),
                            self.profile.profile(),
                            self.profile.paths(),
                        )
                })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::time::Instant;

    use bevy_tasks::IoTaskPool;
    use vmux_ecs::EntityTarget;
    use vmux_session::provider::{ArchiveRead, ArchiveWrite};
    use vmux_session::{ArchiveState, ProviderKind, ProviderSessionId};

    use super::refresh::RefreshTask;
    use super::write::{ArchiveRetryDeadline, WriteAttempt, WriteTask};
    use super::*;

    #[test]
    fn busy_sqlite_retries_through_ecs_and_completes_once_after_unlock() {
        let directory = tempfile::tempdir().unwrap();
        let database = directory.path().join("state_5.sqlite");
        let connection = rusqlite::Connection::open(&database).unwrap();
        connection.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, archived INTEGER, archived_at INTEGER, updated_at INTEGER); INSERT INTO threads VALUES ('busy', 0, NULL, 1); BEGIN EXCLUSIVE;").unwrap();
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                vmux_ecs::time::TimePlugin,
                vmux_ecs::OperationPlugin,
                vmux_job::JobsPlugin,
            ),
            vmux_session::provider::ProviderPlugin,
            ArchivePlugin,
        ));
        app.world_mut().spawn(SourcePaths {
            codex: directory.path().to_path_buf(),
            claude: directory.path().join("claude"),
            vibe: directory.path().join("vibe"),
        });
        app.world_mut().write_message(ProviderArchiveWriteRequest {
            kind: ProviderKind("acp:codex".into()),
            id: ProviderSessionId("busy".into()),
            archived: true,
            revision: 51,
        });
        let deadline = Instant::now() + std::time::Duration::from_secs(4);
        let mut retried = false;
        let mut completions = Vec::new();
        while Instant::now() < deadline {
            app.update();
            if !retried
                && app
                    .world_mut()
                    .query_filtered::<Entity, With<vmux_ecs::time::Deadline<ArchiveRetryDeadline>>>(
                    )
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
            std::thread::sleep(std::time::Duration::from_millis(2));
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
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<ProviderArchiveCompleted>>()
                .drain()
                .count(),
            0
        );
    }

    #[test]
    fn source_despawn_retains_running_native_write_until_drain_and_reports_once() {
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                vmux_ecs::time::TimePlugin,
                vmux_ecs::OperationPlugin,
                vmux_job::JobsPlugin,
            ),
            vmux_session::provider::ProviderPlugin,
            ArchivePlugin,
        ));
        let source = app.world_mut().spawn(SourceKind::Codex.bundle()).id();
        let (started_send, started) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let task = IoTaskPool::get().spawn(async move {
            started_send.send(()).unwrap();
            released.recv().unwrap();
            Ok(ArchiveState::Archived(500))
        });
        let operation = app
            .world_mut()
            .spawn((
                vmux_ecs::Operation::bundle("provider archive")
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
                WriteTask(task),
            ))
            .id();
        let began = started.recv_timeout(std::time::Duration::from_secs(2));
        app.world_mut().entity_mut(source).despawn();
        app.update();
        let held = app.world().get::<WriteTask>(operation).is_some();
        let early = app
            .world_mut()
            .resource_mut::<Messages<ProviderArchiveCompleted>>()
            .drain()
            .count();
        release.send(()).unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(2);
        let mut completions = Vec::new();
        while app.world().get::<WriteTask>(operation).is_some() && Instant::now() < deadline {
            app.update();
            completions.extend(
                app.world_mut()
                    .resource_mut::<Messages<ProviderArchiveCompleted>>()
                    .drain(),
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(began.is_ok());
        assert!(held);
        assert_eq!(early, 0);
        assert_eq!(completions.len(), 1);
        assert!(!completions[0].success);
        assert_eq!(completions[0].revision, 77);
        assert!(app.world().get::<WriteTask>(operation).is_none());
        app.update();
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<ProviderArchiveCompleted>>()
                .drain()
                .count(),
            0
        );
    }

    #[test]
    fn source_despawn_retains_native_archive_read_until_receipt_drain() {
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                vmux_ecs::time::TimePlugin,
                vmux_ecs::OperationPlugin,
                vmux_job::JobsPlugin,
            ),
            vmux_session::provider::ProviderPlugin,
            ArchivePlugin,
        ));
        let source = app.world_mut().spawn(SourceKind::Codex.bundle()).id();
        let (release, released) = std::sync::mpsc::channel();
        let task = IoTaskPool::get().spawn(async move {
            released.recv().unwrap();
            Ok(Some(HashMap::from([(
                "held".to_string(),
                ArchiveState::Archived(10),
            )])))
        });
        let operation = app
            .world_mut()
            .spawn((
                vmux_ecs::Operation::bundle("provider archive read")
                    .unwrap()
                    .running(),
                vmux_ecs::OperationRetained,
                EntityTarget::<Source>::new(source),
                ArchiveRead { generation: 0 },
                RefreshTask(task),
            ))
            .id();
        app.world_mut()
            .entity_mut(source)
            .insert(EntityTarget::<ArchiveRead>::new(operation));
        app.world_mut().entity_mut(source).despawn();
        app.update();
        let held = app.world().get::<RefreshTask>(operation).is_some();
        release.send(()).unwrap();
        let deadline = Instant::now() + std::time::Duration::from_secs(2);
        while app.world().get::<RefreshTask>(operation).is_some() && Instant::now() < deadline {
            app.update();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        app.update();
        assert!(held);
        assert!(app.world().get::<RefreshTask>(operation).is_none());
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
                    vmux_ecs::time::TimePlugin,
                    vmux_job::JobsPlugin,
                ),
                vmux_session::provider::ProviderPlugin,
                ArchivePlugin,
            ));
            let source = app.world_mut().spawn(SourceKind::Codex.bundle()).id();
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
}
