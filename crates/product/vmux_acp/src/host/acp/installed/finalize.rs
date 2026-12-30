use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationState, OperationTarget};
use vmux_job::{BlockingTaskFailed, BlockingTaskRunning};
use vmux_os::installer::store::Receipt;
use vmux_profile::ActiveProfileQuery;

use super::{
    Checked, File, Finished, InstalledAgent, InstalledLaunch, InstalledPhase, Probe, Ready,
};
use crate::host::acp::package::jobs::{FileExists, FileExistsOutcome};
use crate::host::acp::registry::{Catalog, CatalogSource, RegistryAgent};

pub(super) struct FinalizePlugin;

impl Plugin for FinalizePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (files, publish).chain().in_set(InstalledPhase::Finalize),
        )
        .add_systems(PostUpdate, release.after(vmux_job::JobSet::Cleanup));
    }
}

fn files(
    files: Populated<
        (
            Entity,
            Option<&FileExistsOutcome>,
            Option<&BlockingTaskFailed<FileExistsOutcome>>,
        ),
        (
            With<File>,
            Without<Ready>,
            Or<(
                With<FileExistsOutcome>,
                With<BlockingTaskFailed<FileExistsOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, outcome, _) in &files {
        let ready = matches!(outcome, Some(FileExistsOutcome(Ok(FileExists(true)))));
        commands
            .entity(entity)
            .insert(Ready(ready))
            .remove::<(FileExistsOutcome, BlockingTaskFailed<FileExistsOutcome>)>();
    }
}

fn publish(
    probes: Query<
        (
            Entity,
            &Checked,
            Option<&OperationTarget>,
            &OperationState,
            Option<&InstalledLaunch>,
            Option<&Receipt>,
            Has<Finished>,
        ),
        With<Probe>,
    >,
    files: Query<(&ChildOf, Option<&Ready>), With<File>>,
    profiles: Query<ActiveProfileQuery>,
    catalogs: Query<(Entity, &Catalog, &CatalogSource)>,
    policy: Query<&crate::policy::AcpRegistryPolicy>,
    definitions: Query<(&RegistryAgent, &ChildOf)>,
    mut commands: Commands,
) {
    let source = profiles
        .single()
        .ok()
        .zip(catalogs.single().ok())
        .zip(policy.single().ok())
        .and_then(|((current, catalog), policy)| {
            Checked::try_from((current.entity, &current.directories.0, catalog, policy)).ok()
        });
    for (entity, probe_source, target, state, launch, receipt, finished) in &probes {
        if *state != OperationState::Running {
            continue;
        }
        let Some(target) = target else {
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        let mut ready = launch.is_some();
        let mut pending = launch.is_none() && !finished;
        for (parent, result) in &files {
            if parent.parent() != entity {
                continue;
            }
            pending |= result.is_none();
            ready &= result.is_some_and(|ready| ready.0);
        }
        if pending {
            continue;
        }
        if source.as_ref() == Some(probe_source)
            && definitions
                .get(target.entity())
                .is_ok_and(|(_, parent)| parent.parent() == probe_source.catalog)
        {
            let mut owner = commands.entity(target.entity());
            owner.insert(probe_source.clone());
            if ready && let (Some(launch), Some(receipt)) = (launch, receipt) {
                owner.insert((InstalledAgent, launch.clone(), receipt.clone()));
            }
        }
        commands
            .entity(entity)
            .insert((Finished, OperationState::Succeeded));
    }
}

fn release(
    probes: Populated<(Entity, &OperationState), With<Probe>>,
    files: Query<
        (
            Entity,
            &ChildOf,
            &OperationState,
            Has<BlockingTaskRunning<FileExistsOutcome>>,
        ),
        With<File>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::Capture>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, state) in &probes {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let mut pending = captures.iter().any(|target| target.entity() == entity);
        for (child, parent, status, running) in &files {
            if parent.parent() != entity {
                continue;
            }
            if matches!(status, OperationState::Pending | OperationState::Running) {
                commands.entity(child).insert(OperationState::Canceled);
            }
            pending |= running || captures.iter().any(|target| target.entity() == child);
        }
        if pending {
            continue;
        }
        commands.entity(entity).despawn();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}
