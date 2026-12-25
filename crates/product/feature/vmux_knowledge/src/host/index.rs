use std::result::Result;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::not;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::watch::{FileWatch, FileWatchEvent, FileWatchPlugin};
use vmux_ecs::{JobWake, TaskPoll};
use vmux_path::PathIdentity;

use crate::storage::{KnowledgeEnvConfig, ProcessKnowledgeEnv};
use crate::{
    KnowledgeGraphPlugin, KnowledgeIndex, KnowledgeVault, LiveKnowledge, MaterializeKnowledge,
    RawSnapshot,
};

pub(super) struct KnowledgeIndexPlugin;

impl Plugin for KnowledgeIndexPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<KnowledgeEnvConfig>() {
            app.insert_resource(KnowledgeEnvConfig::from(ProcessKnowledgeEnv));
        }
        app.add_plugins(FileWatchPlugin)
            .add_systems(Startup, initialize)
            .add_systems(
                Update,
                (
                    drain_watch.run_if(on_message::<FileWatchEvent>),
                    finish.run_if(any_with_component::<KnowledgeIndexTask>),
                    ApplyDeferred,
                    start
                        .run_if(any_with_component::<KnowledgeIndexDirty>)
                        .run_if(any_with_component::<KnowledgeVault>)
                        .run_if(not(any_with_component::<KnowledgeIndexTask>)),
                )
                    .chain(),
            );
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<KnowledgeGraphPlugin>(),
            "KnowledgeIndexPlugin requires KnowledgeGraphPlugin"
        );
    }
}

fn initialize(env: Res<KnowledgeEnvConfig>, mut commands: Commands) {
    let vault = KnowledgeVault::user();
    let entity = commands
        .spawn((
            Name::new("Knowledge index"),
            KnowledgeIndex::default(),
            LiveKnowledge,
            KnowledgeIndexGeneration(1),
            KnowledgeIndexDirty,
            vault.clone(),
        ))
        .id();
    let io = crate::VaultIo(&vault.root);
    if let Err(error) = io.ensure() {
        tracing::warn!("knowledge vault initialization failed: {error}");
        return;
    }
    if let Err(error) = io.ensure_repository() {
        tracing::warn!("knowledge Git initialization failed: {error}");
    }
    if let Err(error) = crate::storage::AgentConfigPaths::sync_vault(&vault, &env) {
        tracing::warn!("external agent Knowledge sync failed: {error}");
    }
    commands
        .entity(entity)
        .insert(FileWatch::recursive(vault.root.clone()));
}

#[derive(Component)]
struct KnowledgeIndexGeneration(u64);

#[derive(Component)]
struct KnowledgeIndexDirty;

fn drain_watch(
    mut events: MessageReader<FileWatchEvent>,
    mut indexes: Query<
        (Entity, &KnowledgeVault, &mut KnowledgeIndexGeneration),
        With<KnowledgeIndex>,
    >,
    mut commands: Commands,
) {
    let Ok((entity, vault, mut generation)) = indexes.single_mut() else {
        events.clear();
        return;
    };
    let root = std::path::PathBuf::from(PathIdentity::resolve(&vault.root));
    let mut dirty = false;
    for event in events.read() {
        if event.error.is_some() {
            continue;
        }
        let matches = if event.need_rescan {
            event.paths.is_empty()
                || event.paths.iter().any(|path| {
                    let resolved = PathIdentity::resolve(path);
                    resolved.as_path().starts_with(&root) || root.starts_with(resolved.as_path())
                })
        } else {
            event
                .paths
                .iter()
                .any(|path| PathIdentity::resolve(path).as_path().starts_with(&root))
        };
        if matches {
            dirty = true;
        }
    }
    if dirty {
        generation.0 = generation.0.wrapping_add(1);
        commands.entity(entity).insert(KnowledgeIndexDirty);
    }
}

fn start(
    indexes: Query<
        (Entity, &KnowledgeIndexGeneration),
        (With<KnowledgeIndex>, With<KnowledgeIndexDirty>),
    >,
    vault: Single<&KnowledgeVault>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((entity, generation)) = indexes.single() else {
        return;
    };
    let generation = generation.0;
    let root = vault.root.clone();
    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let result = RawSnapshot::capture(&root).map_err(|error| error.to_string());
        if let Some(wake) = wake {
            wake.wake();
        }
        result
    });
    commands.entity(entity).remove::<KnowledgeIndexDirty>();
    commands.spawn(KnowledgeIndexTask {
        owner: entity,
        generation,
        task,
    });
}

#[derive(Component)]
struct KnowledgeIndexTask {
    owner: Entity,
    generation: u64,
    task: Task<Result<RawSnapshot, String>>,
}

fn finish(
    mut tasks: Query<(Entity, &mut KnowledgeIndexTask)>,
    indexes: Query<&KnowledgeIndexGeneration, With<KnowledgeIndex>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(result) = poll.poll(&mut task.task) else {
            continue;
        };
        commands.entity(entity).despawn();
        let Ok(generation) = indexes.get(task.owner) else {
            continue;
        };
        if task.generation != generation.0 {
            commands.entity(task.owner).insert(KnowledgeIndexDirty);
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        match result {
            Ok(snapshot) => {
                commands.trigger(MaterializeKnowledge {
                    entity: task.owner,
                    snapshot,
                });
            }
            Err(error) => tracing::warn!("knowledge index refresh failed: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use vmux_ecs::watch::FileWatchEventKind;
    use vmux_test::TestTempDir;

    use super::*;
    use crate::RawNote;
    use crate::graph::KnowledgeNote;

    struct IndexFixture {
        directory: TestTempDir,
        app: App,
        owner: Entity,
    }

    impl IndexFixture {
        fn new() -> Self {
            let directory = TestTempDir::new("vmux-knowledge-index").unwrap();
            let root = directory.path().canonicalize().unwrap();
            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                KnowledgeGraphPlugin,
                KnowledgeIndexPlugin,
            ));
            let owner = app
                .world_mut()
                .spawn((
                    KnowledgeIndex::default(),
                    KnowledgeIndexGeneration(2),
                    LiveKnowledge,
                ))
                .id();
            app.world_mut().flush();
            app.world_mut().trigger(MaterializeKnowledge {
                entity: owner,
                snapshot: RawSnapshot {
                    root: root.clone(),
                    files: vec![RawNote {
                        path: root.join("note.md"),
                        text: "# Current\n".to_string(),
                    }],
                },
            });
            app.world_mut().flush();
            Self {
                directory,
                app,
                owner,
            }
        }

        fn task(&mut self, generation: u64) -> Entity {
            let root = self.directory.path().canonicalize().unwrap();
            let snapshot = RawSnapshot {
                root: root.clone(),
                files: vec![RawNote {
                    path: root.join("note.md"),
                    text: "# Stale\n".to_string(),
                }],
            };
            let task = IoTaskPool::get().spawn(async move { Ok(snapshot) });
            self.app
                .world_mut()
                .spawn(KnowledgeIndexTask {
                    owner: self.owner,
                    generation,
                    task,
                })
                .id()
        }

        fn drain(&mut self, task: Entity) {
            let deadline = Instant::now() + Duration::from_secs(3);
            while self.app.world().get_entity(task).is_ok() && Instant::now() < deadline {
                self.app.world_mut().run_schedule(Update);
                std::thread::yield_now();
            }
            assert!(
                self.app.world().get_entity(task).is_err(),
                "captured IO must drain"
            );
        }
    }

    #[test]
    fn obsolete_snapshot_is_drained_without_replacing_the_current_catalog() {
        let mut fixture = IndexFixture::new();
        let task = fixture.task(1);
        fixture.drain(task);
        let names = fixture
            .app
            .world_mut()
            .query::<(&KnowledgeNote, &Name)>()
            .iter(fixture.app.world())
            .map(|(_, name)| name.as_str().to_string())
            .collect::<Vec<_>>();
        assert_eq!(names, ["Current"]);
        assert!(
            fixture
                .app
                .world()
                .get::<KnowledgeIndexDirty>(fixture.owner)
                .is_some()
        );
    }

    #[test]
    fn captured_io_drains_even_after_its_catalog_owner_is_removed() {
        let mut fixture = IndexFixture::new();
        let task = fixture.task(2);
        fixture.app.world_mut().despawn(fixture.owner);
        fixture.drain(task);
        assert_eq!(
            fixture
                .app
                .world_mut()
                .query::<&KnowledgeIndex>()
                .iter(fixture.app.world())
                .count(),
            0
        );
        assert_eq!(
            fixture
                .app
                .world_mut()
                .query::<&KnowledgeNote>()
                .iter(fixture.app.world())
                .count(),
            0
        );
    }

    #[test]
    fn watch_events_dirty_the_index_only_for_paths_inside_the_vault() {
        let mut fixture = IndexFixture::new();
        let outside = TestTempDir::new("vmux-knowledge-outside").unwrap();
        let root = fixture.directory.path().canonicalize().unwrap();
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.owner)
            .insert(KnowledgeVault::at(root.clone()));

        fixture
            .app
            .world_mut()
            .write_message(FileWatchEvent::changed(
                vec![outside.path().join("other.md")],
                FileWatchEventKind::Modified,
            ));
        fixture.app.world_mut().run_schedule(Update);
        assert_eq!(
            fixture
                .app
                .world()
                .get::<KnowledgeIndexGeneration>(fixture.owner)
                .unwrap()
                .0,
            2
        );
        assert!(
            fixture
                .app
                .world()
                .get::<KnowledgeIndexDirty>(fixture.owner)
                .is_none()
        );

        fixture
            .app
            .world_mut()
            .write_message(FileWatchEvent::changed(
                vec![root.join("notes/updated.md")],
                FileWatchEventKind::Modified,
            ));
        fixture.app.world_mut().run_schedule(Update);
        assert_eq!(
            fixture
                .app
                .world()
                .get::<KnowledgeIndexGeneration>(fixture.owner)
                .unwrap()
                .0,
            3
        );
    }
}
