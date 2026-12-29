use super::{Creating, ExecutableFor, Files};
use crate::install_io::{
    Link, LinkOutcome, MakeExecutableOutcome, WriteReceipt, WriteReceiptOutcome,
};
use vmux_ecs::{OperationBundle, OperationTarget};
use vmux_os::installer::temporary::{
    CloseTemporary, CloseTemporaryOutcome, TemporaryDirectory, TemporaryExclusive,
    TemporaryTransfer,
};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::lsp::InstallPhase;
use vmux_ecs::{OperationRetained, OperationState};
use vmux_job::BlockingTaskFailed;

use super::{
    Activating, CleanupFailed, CleanupFor, Completed, ConfigurationPending, Downloading,
    InstallStage, Lease, LinkFor, Linking, Outcome, PendingInstall, Progress, Released, Retry,
    Source, Writing,
};
use crate::activation::{self, Activation};
use crate::store::Receipt;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FinalizePhase {
    Commit,
    Observe,
}

pub(super) struct FinalizePlugin;

impl Plugin for FinalizePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (FinalizePhase::Commit, FinalizePhase::Observe)
                .chain()
                .in_set(InstallStage::Finalize),
        )
        .add_systems(
            Update,
            (receipt, receipted, activated, linked)
                .chain()
                .in_set(FinalizePhase::Commit),
        )
        .add_systems(
            Update,
            (progress, retry).chain().in_set(FinalizePhase::Observe),
        )
        .add_systems(
            PostUpdate,
            (drain, closed, ApplyDeferred, wake)
                .chain()
                .after(vmux_job::JobSet::Cleanup),
        );
    }
}

fn receipt(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static Receipt,
            &'static TemporaryDirectory,
            &'static OperationState,
        ),
        (
            With<Files>,
            Without<Writing>,
            Without<Activating>,
            Without<Linking>,
            Without<Outcome>,
        ),
    >,
    probes: Query<
        '_,
        '_,
        (
            Entity,
            &'static ExecutableFor,
            Option<&'static MakeExecutableOutcome>,
            Option<&'static BlockingTaskFailed<MakeExecutableOutcome>>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, receipt, staging, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let mut pending = false;
        let mut failure = None;
        for (_, owner, outcome, failed) in &probes {
            if owner.0 != entity {
                continue;
            }
            match (outcome, failed) {
                (None, None) => pending = true,
                (Some(MakeExecutableOutcome(Ok(()))), _) => {}
                (Some(MakeExecutableOutcome(Err(error))), _) => failure = Some(error.clone()),
                (None, Some(failed)) => failure = Some(failed.error.to_string()),
            }
        }
        if pending {
            continue;
        }
        for (probe, owner, _, _) in &probes {
            if owner.0 == entity {
                commands.entity(probe).despawn();
            }
        }
        if let Some(error) = failure {
            commands
                .entity(entity)
                .insert((Outcome(Err(error)), OperationState::Failed));
            continue;
        }
        commands.entity(entity).remove::<Files>().insert((
            Writing,
            WriteReceipt {
                directory: staging.path.join("package"),
                receipt: receipt.clone(),
                staging: Some(staging.clone()),
            },
        ));
    }
}

fn receipted(
    requests: Query<
        '_,
        '_,
        (
            Entity,
            &'static PendingInstall,
            &'static Source,
            &'static TemporaryDirectory,
            Option<&'static WriteReceiptOutcome>,
            Option<&'static BlockingTaskFailed<WriteReceiptOutcome>>,
            &'static OperationState,
        ),
        (
            With<Writing>,
            Or<(
                With<WriteReceiptOutcome>,
                With<BlockingTaskFailed<WriteReceiptOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, request, source, staging, outcome, failed, state) in &requests {
        commands.entity(entity).remove::<(
            Writing,
            WriteReceiptOutcome,
            BlockingTaskFailed<WriteReceiptOutcome>,
        )>();
        if *state != OperationState::Running {
            continue;
        }
        match (outcome, failed) {
            (Some(WriteReceiptOutcome(Ok(()))), _) => {
                let activation = commands
                    .spawn((
                        OperationBundle::named("lsp.package.activation").running(),
                        OperationRetained,
                        Activation {
                            owner: entity,
                            store: request.store.clone(),
                            name: source.name.clone(),
                            backup: staging.path.join("previous"),
                        },
                        staging.clone(),
                    ))
                    .id();
                commands.entity(entity).insert(Activating(activation));
            }
            (Some(WriteReceiptOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert((Outcome(Err(error.clone())), OperationState::Failed));
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert((
                    Outcome(Err(failed.error.to_string())),
                    OperationState::Failed,
                ));
            }
            (None, None) => {}
        }
    }
}

fn activated(
    requests: Query<(
        Entity,
        &PendingInstall,
        &Receipt,
        &Activating,
        &OperationState,
    )>,
    activations: Query<(
        Option<&activation::Completed>,
        Option<&vmux_ecs::OperationError>,
        Has<activation::RestoreFailed>,
    )>,
    mut commands: Commands,
) {
    for (entity, request, receipt, activation, state) in &requests {
        let Ok((result, error, failed)) = activations.get(activation.0) else {
            continue;
        };
        if failed {
            if let Some(error) = error {
                commands.entity(entity).insert((
                    Outcome(Err(error.0.as_str().into())),
                    Completed(Err(error.0.as_str().into())),
                    OperationState::Failed,
                ));
            }
            continue;
        }
        let Some(result) = result else { continue };
        commands.entity(activation.0).despawn();
        commands.entity(entity).remove::<Activating>();
        if *state != OperationState::Running {
            continue;
        }
        if let Err(error) = &result.0 {
            commands
                .entity(entity)
                .insert((Outcome(Err(error.clone())), OperationState::Failed));
            continue;
        }
        for (name, file) in &receipt.bin {
            commands.spawn((
                LinkFor(entity),
                OperationBundle::named("lsp.package.link").running(),
                OperationRetained,
                OperationTarget::new(entity),
                Link {
                    store: request.store.clone(),
                    package: receipt.name.clone(),
                    name: name.clone(),
                    file: file.clone(),
                },
            ));
        }
        commands.entity(entity).insert(Linking);
    }
}

fn linked(
    requests: Query<(Entity, &Receipt, &OperationState), With<Linking>>,
    links: Query<
        '_,
        '_,
        (
            Entity,
            &'static LinkFor,
            Option<&'static LinkOutcome>,
            Option<&'static BlockingTaskFailed<LinkOutcome>>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, receipt, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let mut pending = false;
        let mut failure = None;
        for (_, owner, outcome, failed) in &links {
            if owner.0 != entity {
                continue;
            }
            match (outcome, failed) {
                (None, None) => pending = true,
                (Some(LinkOutcome(Ok(()))), _) => {}
                (Some(LinkOutcome(Err(error))), _) => failure = Some(error.clone()),
                (None, Some(failed)) => failure = Some(failed.error.to_string()),
            }
        }
        if pending {
            continue;
        }
        for (link, owner, _, _) in &links {
            if owner.0 == entity {
                commands.entity(link).despawn();
            }
        }
        commands.entity(entity).remove::<Linking>();
        match failure {
            Some(error) => {
                commands
                    .entity(entity)
                    .insert((Outcome(Err(error)), OperationState::Failed));
            }
            None => {
                commands
                    .entity(entity)
                    .insert((Outcome(Ok(receipt.clone())), OperationState::Succeeded));
            }
        }
    }
}

fn progress(mut downloads: Query<(&Source, &Downloading, &mut Progress)>) {
    for (source, updates, mut progress) in &mut downloads {
        for update in updates.0.try_iter() {
            let pct = update
                .total
                .filter(|total| *total > 0)
                .map(|total| ((update.bytes.saturating_mul(100) / total).min(100)) as u8);
            *progress = Progress::for_source(source, InstallPhase::Downloading, pct, "downloading");
        }
    }
}

fn retry(
    mut requests: PopulatedMessageReader<Retry>,
    activations: Query<&Activating>,
    failed: Query<(), With<activation::RestoreFailed>>,
    cleanup: Query<(Entity, &CleanupFor, &TemporaryDirectory), With<CleanupFailed>>,
    mut restore: MessageWriter<activation::Retry>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if let Ok(activation) = activations.get(request.entity)
            && failed.contains(activation.0)
        {
            restore.write(activation::Retry {
                entity: activation.0,
            });
        }
        for (entity, owner, staging) in &cleanup {
            if owner.0 == request.entity {
                commands
                    .entity(entity)
                    .remove::<CleanupFailed>()
                    .insert(CloseTemporary {
                        staging: staging.clone(),
                    });
            }
        }
    }
}

fn drain(
    requests: Populated<
        '_,
        '_,
        (
            Entity,
            &'static OperationState,
            Option<&'static Outcome>,
            Option<&'static TemporaryDirectory>,
            Option<&'static TemporaryTransfer>,
            Has<ConfigurationPending>,
        ),
        (With<PendingInstall>, Without<Released>, Without<Activating>),
    >,
    native: Query<&OperationTarget, With<vmux_job::Capture>>,
    probes: Query<(Entity, &ExecutableFor)>,
    links: Query<(Entity, &LinkFor)>,
    cleanup: Query<&CleanupFor>,
    mut commands: Commands,
) {
    for (entity, state, outcome, staging, transfer, configuration) in &requests {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if native.iter().any(|target| {
            target.entity() == entity
                || probes
                    .get(target.entity())
                    .is_ok_and(|(_, owner)| owner.0 == entity)
                || links
                    .get(target.entity())
                    .is_ok_and(|(_, owner)| owner.0 == entity)
        }) {
            continue;
        }
        if let Some(transfer) = transfer {
            commands
                .entity(entity)
                .remove::<(Creating, TemporaryTransfer)>();
            if let Ok(staging) = transfer.receiver.try_recv() {
                commands.entity(entity).insert(staging);
                continue;
            }
        }
        for (probe, owner) in &probes {
            if owner.0 == entity {
                commands.entity(probe).despawn();
            }
        }
        for (link, owner) in &links {
            if owner.0 == entity {
                commands.entity(link).despawn();
            }
        }
        if cleanup.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        let result = outcome
            .map(|outcome| outcome.0.clone())
            .unwrap_or_else(|| Err("LSP install canceled".into()));
        if let Some(staging) = staging {
            if !TemporaryExclusive::from(staging).0 {
                continue;
            }
            commands.spawn((
                CleanupFor(entity),
                OperationBundle::named("lsp.package.cleanup").running(),
                OperationRetained,
                staging.clone(),
                CloseTemporary {
                    staging: staging.clone(),
                },
            ));
            commands.entity(entity).remove::<TemporaryDirectory>();
        } else {
            let mut owner = commands.entity(entity);
            if !configuration {
                owner.remove::<Lease>();
            }
            owner.insert((Completed(result), Released));
        }
    }
}

fn closed(
    cleanup: Populated<
        '_,
        '_,
        (
            Entity,
            &'static CleanupFor,
            Option<&'static CloseTemporaryOutcome>,
            Option<&'static BlockingTaskFailed<CloseTemporaryOutcome>>,
            Has<CleanupFailed>,
        ),
    >,
    owners: Query<(Option<&Outcome>, Has<ConfigurationPending>), With<PendingInstall>>,
    mut commands: Commands,
) {
    for (entity, owner, outcome, failed_task, failed) in &cleanup {
        if failed {
            continue;
        }
        match (outcome, failed_task) {
            (Some(CloseTemporaryOutcome(Ok(()))), _) => {
                let Ok((result, configuration)) = owners.get(owner.0) else {
                    commands.entity(entity).despawn();
                    continue;
                };
                let outcome = result
                    .map(|outcome| outcome.0.clone())
                    .unwrap_or_else(|| Err("LSP install canceled".into()));
                if !configuration {
                    commands.entity(owner.0).try_remove::<Lease>();
                }
                commands
                    .entity(owner.0)
                    .try_insert((Completed(outcome), Released));
                commands.entity(entity).despawn();
            }
            (Some(CloseTemporaryOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .remove::<(
                        CloseTemporaryOutcome,
                        BlockingTaskFailed<CloseTemporaryOutcome>,
                    )>()
                    .insert(CleanupFailed);
                commands
                    .entity(owner.0)
                    .try_insert(Completed(Err(format!("LSP cleanup failed: {error}"))));
            }
            (None, Some(error)) => {
                commands
                    .entity(entity)
                    .remove::<(
                        CloseTemporaryOutcome,
                        BlockingTaskFailed<CloseTemporaryOutcome>,
                    )>()
                    .insert(CleanupFailed);
                commands.entity(owner.0).try_insert(Completed(Err(format!(
                    "LSP cleanup failed: {}",
                    error.error
                ))));
            }
            (None, None) => {}
        }
    }
}

fn wake(
    progress: Query<'_, '_, Entity, Or<(Changed<Progress>, Added<TemporaryDirectory>)>>,
    cleanup: Query<'_, '_, Entity, Or<(Added<CleanupFor>, Changed<CleanupFailed>)>>,
    complete: Query<'_, '_, Entity, Or<(Added<Completed>, Added<Released>)>>,
    If(wake): If<Res<vmux_ecs::JobWake>>,
) {
    if !progress.is_empty() || !cleanup.is_empty() || !complete.is_empty() {
        wake.0.wake_by_ref();
    }
}
