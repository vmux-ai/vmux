use std::collections::HashMap;
use std::path::PathBuf;
use std::task::Waker;
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::{EntityTarget, JobWake, TaskPoll};
use vmux_session::ArchiveState;
use vmux_session::provider::{ArchiveRead, ArchivesReceived, Generation, Source, Started};

use super::{RefreshRequested, StorageReads};
use crate::host::external::{ExternalPhase, SourceKind, codex};

pub(super) struct RefreshPlugin;

impl bevy_app::prelude::Plugin for RefreshPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (finish, refresh)
                .chain()
                .in_set(ExternalPhase::ArchiveRefresh),
        );
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct RefreshTask(
    pub(super) Task<Result<Option<HashMap<String, ArchiveState>>, String>>,
);

impl RefreshTask {
    fn spawn(root: PathBuf, wake: Option<Waker>) -> Self {
        Self(IoTaskPool::get().spawn(async move {
            let result = codex::Reader::at(&root).archives();
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        }))
    }
}

fn refresh(
    storage: StorageReads,
    sources: Query<
        (
            Entity,
            &SourceKind,
            &Generation,
            Option<&EntityTarget<ArchiveRead>>,
        ),
        (With<Source>, With<RefreshRequested>),
    >,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Some((source, _, generation, target)) = sources
        .iter()
        .find(|(_, kind, _, _)| **kind == SourceKind::Codex)
    else {
        return;
    };
    if target.is_some() {
        return;
    }
    if let Some(paths) = storage.paths() {
        let operation = commands
            .spawn((
                ArchiveRead {
                    generation: generation.0,
                },
                Started(Instant::now()),
                EntityTarget::<Source>::new(source),
                vmux_ecs::OperationRetained,
                storage.context(),
                vmux_ecs::Operation::bundle("provider archive read")
                    .expect("archive read operation kind")
                    .running(),
                RefreshTask::spawn(
                    paths.codex.clone(),
                    wake.as_deref().map(|wake: &JobWake| wake.0.clone()),
                ),
            ))
            .id();
        commands
            .entity(source)
            .insert(EntityTarget::<ArchiveRead>::new(operation));
        commands.entity(source).remove::<RefreshRequested>();
    }
}

fn finish(
    mut tasks: Query<(Entity, &mut RefreshTask)>,
    mut observations: MessageWriter<ArchivesReceived>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (operation, mut task) in &mut tasks {
        let Some(result) = TaskPoll(wake.as_deref()).poll(&mut task.0) else {
            continue;
        };
        observations.write(ArchivesReceived { operation, result });
        commands.entity(operation).remove::<RefreshTask>();
    }
}
