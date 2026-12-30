use std::collections::HashMap;
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::ArchiveState;
use vmux_contract::session::provider::{
    ArchiveRead, ArchivesReceived, Generation, NativeContext, Source, Started,
};
use vmux_ecs::EntityTarget;
use vmux_job::{
    BlockingRuntime, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskSpawned, JobWake, Lane,
};

use super::RefreshRequested;
use crate::host::acp::environment::{AcpEnvConfig, ProcessAcpEnv};
use crate::host::external::{ExternalPhase, SourceKind, SourcePaths, codex};

pub(super) struct RefreshPlugin;

impl Plugin for RefreshPlugin {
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
    paths: Option<Single<&SourcePaths>>,
    env: Option<Res<AcpEnvConfig>>,
    profiles: Query<vmux_profile::ActiveProfileQuery>,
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
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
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
    let resolved_paths = paths.as_ref().map(|paths| (***paths).clone()).or_else(|| {
        let env = env
            .as_deref()
            .cloned()
            .unwrap_or_else(|| AcpEnvConfig::from(ProcessAcpEnv));
        SourcePaths::try_from(&env).ok()
    });
    if let Some(paths) = resolved_paths {
        let current = profiles.single().ok();
        let context = NativeContext::capture(
            current.as_ref().map(|profile| profile.entity),
            current.as_ref().map(|profile| &profile.profile.0),
            current.as_ref().map(|profile| &profile.directories.0),
        );
        let root = paths.codex.clone();
        let operation = commands
            .spawn((
                ArchiveRead {
                    generation: generation.0,
                },
                Started(Instant::now()),
                EntityTarget::<Source>::new(source),
                vmux_ecs::OperationRetained,
                context,
                vmux_ecs::OperationBundle::named("provider archive read").running(),
            ))
            .id();
        if !BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            operation,
            Lane::Short,
            move |_| {
                ArchiveRefreshOutcome(Some(TryFrom::try_from(&codex::Reader::from(
                    root.as_path(),
                ))))
            },
        ))
        .0
        {
            commands.entity(operation).despawn();
            return;
        }
        commands
            .entity(source)
            .insert(EntityTarget::<ArchiveRead>::new(operation));
        commands.entity(source).remove::<RefreshRequested>();
    }
}

fn finish(
    mut tasks: Populated<
        (
            Entity,
            Option<&mut ArchiveRefreshOutcome>,
            Option<&BlockingTaskFailed<ArchiveRefreshOutcome>>,
        ),
        Or<(
            With<ArchiveRefreshOutcome>,
            With<BlockingTaskFailed<ArchiveRefreshOutcome>>,
        )>,
    >,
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
