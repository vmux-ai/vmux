use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, futures_lite::future};
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use vmux_ecs::EntityTarget;
use vmux_session::ArchiveState;
use vmux_session::provider::{ArchiveRead, ArchivesReceived, Generation, Source, Started};

use super::{RefreshRequested, StorageReads};
use crate::host::external::{ExternalPhase, SourceKind, codex};

pub(super) struct RefreshPlugin;

impl bevy::prelude::Plugin for RefreshPlugin {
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
pub(super) struct RefreshTask(
    pub(super) Task<Result<Option<HashMap<String, ArchiveState>>, String>>,
);

impl RefreshTask {
    fn spawn(root: PathBuf, wake: Option<bevy::winit::EventLoopProxy<WinitUserEvent>>) -> Self {
        Self(IoTaskPool::get().spawn(async move {
            let result = codex::Reader::at(&root).archives();
            if let Some(wake) = wake {
                let _ = wake.send_event(WinitUserEvent::WakeUp);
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
    proxy: Option<Res<EventLoopProxyWrapper>>,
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
                    proxy.as_deref().map(|proxy| (**proxy).clone()),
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
    mut commands: Commands,
) {
    for (operation, mut task) in &mut tasks {
        let Some(result) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        observations.write(ArchivesReceived { operation, result });
        commands.entity(operation).remove::<RefreshTask>();
    }
}
