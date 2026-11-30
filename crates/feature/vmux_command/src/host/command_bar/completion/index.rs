use bevy::prelude::*;
use bevy::tasks::{block_on, futures_lite::future};
use bevy::winit::EventLoopProxyWrapper;
use std::time::Instant;

use super::{
    CompletionIndex, CompletionPhase, CompletionRoot, PendingProjectCompletion, RootSnapshotQuery,
    RootWalkBuiltAt, RootWalkTask, Sources,
};

pub(super) struct IndexPlugin;

impl Plugin for IndexPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn).add_systems(
            Update,
            (sync_roots, poll_walks)
                .chain()
                .in_set(CompletionPhase::Walks),
        );
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((Name::new("Project file index"), CompletionIndex::default()));
}

fn sync_roots(
    sources: Sources,
    pending: Query<&PendingProjectCompletion>,
    existing_roots: RootSnapshotQuery,
    mut index: Single<&mut CompletionIndex>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let mut wanted = sources.all();
    for waiting in &pending {
        Sources::include(&mut wanted, &waiting.roots);
    }
    for (entity, root, _, built_at, walking) in &existing_roots {
        if !wanted.contains(&root.0) {
            commands.entity(entity).despawn();
            index.generation += 1;
            continue;
        }
        if !walking && built_at.is_some_and(RootWalkBuiltAt::expired) {
            commands
                .entity(entity)
                .insert(RootWalkTask::spawn(&root.0, proxy.as_deref()));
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
            RootWalkTask::spawn(root, proxy.as_deref()),
        ));
    }
}

fn poll_walks(
    mut tasks: Query<(Entity, &mut RootWalkTask)>,
    mut index: Single<&mut CompletionIndex>,
    mut commands: Commands,
) {
    for (entity, mut task) in &mut tasks {
        let Some(walk) = block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<RootWalkTask>()
            .insert((walk, RootWalkBuiltAt(Instant::now())));
        index.generation += 1;
    }
}
