use std::collections::HashMap;
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::EntityTarget;
use vmux_job::{BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, Lane};
use vmux_session::ArchiveState;
use vmux_session::provider::{ArchiveRead, ArchivesReceived, Generation, Source, Started};

use super::{RefreshRequested, StorageReads};
use crate::host::external::{ExternalPhase, SourceKind, codex};

pub(super) struct RefreshPlugin;

impl bevy_app::prelude::Plugin for RefreshPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<ArchiveRefreshOutcome>::default())
            .add_systems(
                Update,
                (finish, refresh)
                    .chain()
                    .in_set(ExternalPhase::ArchiveRefresh),
            );
    }
}

#[derive(Component)]
pub(super) struct ArchiveRefreshOutcome(
    pub(super) Option<Result<Option<HashMap<String, ArchiveState>>, String>>,
);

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
    mut commands: Commands,
    mut submit: BlockingSubmit,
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
        let root = paths.codex.clone();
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
            ))
            .id();
        if !submit.spawn(operation, Lane::Short, move || {
            ArchiveRefreshOutcome(Some(codex::Reader::at(&root).archives()))
        }) {
            commands.entity(operation).despawn();
            return;
        }
        commands
            .entity(source)
            .insert(EntityTarget::<ArchiveRead>::new(operation));
        commands.entity(source).remove::<RefreshRequested>();
    }
}

type CompletedRefreshes<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static mut ArchiveRefreshOutcome>,
        Option<&'static BlockingTaskFailed<ArchiveRefreshOutcome>>,
    ),
    Or<(
        With<ArchiveRefreshOutcome>,
        With<BlockingTaskFailed<ArchiveRefreshOutcome>>,
    )>,
>;

fn finish(
    mut tasks: CompletedRefreshes,
    mut observations: MessageWriter<ArchivesReceived>,
    mut commands: Commands,
) {
    for (operation, outcome, failed) in &mut tasks {
        let result = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("archive refresh result consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        observations.write(ArchivesReceived { operation, result });
        commands.entity(operation).remove::<(
            ArchiveRefreshOutcome,
            BlockingTaskFailed<ArchiveRefreshOutcome>,
        )>();
    }
}
