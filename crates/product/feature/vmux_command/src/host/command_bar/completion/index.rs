use crate::host::snapshot::{CommandBarProjectRoots, CommandBarWorkspaceSnapshot};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;
use vmux_ecs::time::Clock;
use vmux_ecs::{JobWake, TaskPoll};

use super::{
    CompletionIndex, CompletionPhase, CompletionRoot, CompletionRoots, PendingProjectCompletion,
    ROOT_WALK_TTL, RootWalkBuiltAt, RootWalkOutcome, RootWalkTask,
};

pub(super) struct IndexPlugin;

impl Plugin for IndexPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn).add_systems(
            Update,
            (sync_roots, ApplyDeferred, poll_walks)
                .chain()
                .in_set(CompletionPhase::Walks),
        );
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((Name::new("Project file index"), CompletionIndex::default()));
}

fn sync_roots(
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    projects: Single<&CommandBarProjectRoots>,
    pending: Query<&PendingProjectCompletion>,
    existing_roots: Query<(
        Entity,
        &CompletionRoot,
        Option<&RootWalkOutcome>,
        Option<&RootWalkBuiltAt>,
        Has<RootWalkTask>,
    )>,
    mut index: Single<&mut CompletionIndex>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let mut wanted = Vec::<PathBuf>::from(CompletionRoots(*workspace, *projects));
    for waiting in &pending {
        for root in &waiting.roots {
            if !wanted.contains(root) {
                wanted.push(root.clone());
            }
        }
    }
    let mut seen = HashSet::new();
    for (entity, root, _, built_at, walking) in &existing_roots {
        if !wanted.contains(&root.0) || !seen.insert(root.0.clone()) {
            commands.entity(entity).despawn();
            index.generation += 1;
            continue;
        }
        if !walking
            && built_at.is_some_and(|built| now.saturating_duration_since(built.0) > ROOT_WALK_TTL)
        {
            commands
                .entity(entity)
                .insert(RootWalkTask::from((root.0.as_path(), wake.as_deref())));
        }
    }
    for root in &wanted {
        if existing_roots
            .iter()
            .any(|(_, existing, _, _, _)| &existing.0 == root)
        {
            continue;
        }
        commands.spawn((
            CompletionRoot(root.clone()),
            RootWalkTask::from((root.as_path(), wake.as_deref())),
        ));
    }
}

fn poll_walks(
    mut tasks: Populated<(Entity, &mut RootWalkTask)>,
    mut index: Single<&mut CompletionIndex>,
    clock: Option<Res<Clock>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(walk) = poll.poll(&mut task.0) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<RootWalkTask>()
            .insert((walk, RootWalkBuiltAt(now)));
        index.generation += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};
    use std::time::Duration;

    use vmux_test::{JobWake as TestJobWake, TempDir};

    use super::*;
    use crate::host::command_bar::completion::RootWalkOutcome;
    use crate::host::snapshot::{
        CommandBarProjectRoots, CommandBarWorkSnapshot, CommandBarWorkspaceSnapshot,
    };

    struct Gate(Arc<Mutex<(bool, Option<Waker>)>>);

    impl Future for Gate {
        type Output = ();

        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            let mut state = self.0.lock().unwrap();
            if state.0 {
                Poll::Ready(())
            } else {
                state.1 = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }

    #[test]
    fn poll_walks_registers_job_wake_on_pending_task() {
        bevy_tasks::IoTaskPool::get_or_init(|| {
            bevy_tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let (wake, wakes) = TestJobWake::channel(8);
        let mut app = App::new();
        app.add_plugins(IndexPlugin).insert_resource(wake);
        let gate = Arc::new(Mutex::new((false, None::<Waker>)));
        let gate_task = Arc::clone(&gate);
        let root = app
            .world_mut()
            .spawn((
                CompletionRoot(std::path::PathBuf::from("/tmp/vmux-walk-test")),
                RootWalkTask(bevy_tasks::IoTaskPool::get().spawn(async move {
                    Gate(gate_task).await;
                    RootWalkOutcome::default()
                })),
            ))
            .id();
        app.update();
        let _ = wakes.try_iter().count();
        {
            let mut state = gate.lock().unwrap();
            state.0 = true;
            if let Some(waker) = state.1.take() {
                waker.wake();
            }
        }
        wakes
            .recv_timeout(Duration::from_secs(2))
            .expect("pending walk task should fire job wake");
        app.update();
        assert!(app.world().get::<RootWalkTask>(root).is_none());
    }

    #[test]
    fn despawning_unwanted_root_with_ready_walk_task_does_not_panic() {
        bevy_tasks::IoTaskPool::get_or_init(|| {
            bevy_tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let mut app = App::new();
        app.add_plugins(IndexPlugin);
        app.world_mut().spawn((
            CommandBarWorkspaceSnapshot::default(),
            CommandBarProjectRoots::default(),
            CommandBarWorkSnapshot::default(),
        ));
        let root = app
            .world_mut()
            .spawn((
                CompletionRoot(std::path::PathBuf::from("/tmp/vmux-unwanted-root")),
                RootWalkTask(
                    bevy_tasks::IoTaskPool::get().spawn(async { RootWalkOutcome::default() }),
                ),
            ))
            .id();
        std::thread::sleep(Duration::from_millis(20));
        app.update();
        assert!(app.world().get_entity(root).is_err());
    }

    #[test]
    fn sync_roots_deduplicates_duplicate_completion_roots() {
        bevy_tasks::IoTaskPool::get_or_init(|| {
            bevy_tasks::TaskPoolBuilder::new().num_threads(2).build()
        });
        let dir = TempDir::new("vmux-command-index").unwrap();
        let path = dir.path().to_path_buf();
        let mut app = App::new();
        app.add_plugins(IndexPlugin);
        app.world_mut().spawn((
            CommandBarWorkspaceSnapshot {
                project_root: Some(path.to_string_lossy().into_owned()),
                ..Default::default()
            },
            CommandBarProjectRoots::default(),
            CommandBarWorkSnapshot::default(),
        ));
        app.world_mut().spawn(CompletionRoot(path.clone()));
        app.world_mut().spawn(CompletionRoot(path.clone()));

        app.update();

        let count = app
            .world_mut()
            .query::<&CompletionRoot>()
            .iter(app.world())
            .filter(|root| root.0 == path)
            .count();
        assert_eq!(count, 1);
    }
}
