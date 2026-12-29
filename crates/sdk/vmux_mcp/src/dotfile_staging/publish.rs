use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationState, OperationTarget};
use vmux_job::BlockingTaskFailed;
use vmux_tool::io::{
    FileIdentity, MovePath, MovePathOutcome, ObservePath, ObservePathOutcome, PathReceiptOps,
};
use vmux_tool::storage::{
    ManifestOnly, ManifestReceipt, ManifestReceiptOps, WriteOutcome, WriteSpec,
};

use super::{
    Activated, Activating, Before, Committed, ConfigurationPublished, CopiesComplete, Destination,
    Failure, ObservingStaged, Package, Receipt, Saving, Stage, StagedPath, Staging,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PublishPhase {
    Activate,
    Save,
}

pub(super) struct PublishPlugin;

impl Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (PublishPhase::Activate, PublishPhase::Save)
                .chain()
                .in_set(Stage::Publish),
        )
        .add_systems(
            Update,
            (observe_staged, staged_observed, activate, activated)
                .chain()
                .in_set(PublishPhase::Activate),
        )
        .add_systems(Update, (save, saved).chain().in_set(PublishPhase::Save));
    }
}

fn observe_staged(
    work: Query<(Entity, &Staging, &OperationState), (With<CopiesComplete>, Without<Failure>)>,
    packages: Query<
        (Entity, &ChildOf, &Name),
        (
            With<Package>,
            Without<ObservingStaged>,
            Without<FileIdentity>,
        ),
    >,
    mut commands: Commands,
) {
    for (owner, staging, state) in &work {
        if *state != OperationState::Running {
            continue;
        }
        for (entity, parent, name) in &packages {
            if parent.parent() != owner {
                continue;
            }
            let path = staging.0.path.join(name.as_str());
            commands.entity(entity).insert((
                ObservingStaged,
                StagedPath(path.clone()),
                ObservePath { path },
            ));
        }
    }
}

fn staged_observed(
    packages: Query<
        (
            Entity,
            &ChildOf,
            Option<&ObservePathOutcome>,
            Option<&BlockingTaskFailed<ObservePathOutcome>>,
        ),
        (
            With<ObservingStaged>,
            Or<(
                With<ObservePathOutcome>,
                With<BlockingTaskFailed<ObservePathOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, owner, outcome, failed) in &packages {
        commands.entity(entity).remove::<(
            ObservingStaged,
            ObservePathOutcome,
            BlockingTaskFailed<ObservePathOutcome>,
        )>();
        let metadata = match (outcome, failed) {
            (Some(ObservePathOutcome(Ok(facts))), _) => {
                facts.metadata.as_ref().filter(|metadata| metadata.is_dir())
            }
            (Some(ObservePathOutcome(Err(error))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(failed.error.to_string()));
                continue;
            }
            (None, None) => continue,
        };
        let Some(metadata) = metadata else {
            commands
                .entity(owner.parent())
                .insert(Failure("staged package directory is unavailable".into()));
            continue;
        };
        match FileIdentity::from_metadata(metadata) {
            Ok(identity) => {
                commands.entity(entity).insert(identity);
            }
            Err(error) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.to_string()));
            }
        }
    }
}

fn activate(
    work: Query<(Entity, &OperationState), (With<CopiesComplete>, Without<Failure>)>,
    packages: Query<(
        Entity,
        &ChildOf,
        &Name,
        &StagedPath,
        &Destination,
        &FileIdentity,
        &Receipt,
        Has<Activating>,
        Has<Activated>,
    )>,
    mut commands: Commands,
) {
    for (owner, state) in &work {
        if *state != OperationState::Running {
            continue;
        }
        let mut next: Option<(
            Entity,
            &Name,
            &StagedPath,
            &Destination,
            &FileIdentity,
            &Receipt,
        )> = None;
        let mut pending = false;
        for (entity, parent, name, staged, target, identity, receipt, activating, activated) in
            &packages
        {
            if parent.parent() != owner || activated {
                continue;
            }
            if activating {
                pending = true;
                break;
            }
            if next.is_none_or(|(_, old, ..)| name.as_str() < old.as_str()) {
                next = Some((entity, name, staged, target, identity, receipt));
            }
        }
        if pending {
            continue;
        }
        let Some((entity, _, staged, target, identity, receipt)) = next else {
            continue;
        };
        commands.entity(entity).insert((
            Activating,
            MovePath {
                source: staged.0.clone(),
                target: target.0.clone(),
                expected: *identity,
                receipt: receipt.0.clone(),
            },
        ));
    }
}

fn activated(
    packages: Query<
        (
            Entity,
            &ChildOf,
            &Receipt,
            Option<&MovePathOutcome>,
            Option<&BlockingTaskFailed<MovePathOutcome>>,
            Has<MovePath>,
        ),
        With<Activating>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::Capture>>,
    mut commands: Commands,
) {
    for (entity, parent, receipt, outcome, failed, requested) in &packages {
        if requested || captures.iter().any(|target| target.entity() == entity) {
            continue;
        }
        commands.entity(entity).remove::<(
            Activating,
            MovePathOutcome,
            BlockingTaskFailed<MovePathOutcome>,
        )>();
        if PathReceiptOps(&receipt.0).changed() {
            commands.entity(entity).insert(Activated);
        }
        match (outcome, failed) {
            (Some(MovePathOutcome(Ok(_))), _) => {}
            (Some(MovePathOutcome(Err(error))), _) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure(failed.error.to_string()));
            }
            (None, None) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure("package activation result is unavailable".into()));
            }
        }
    }
}

fn save(
    work: Query<
        (Entity, &Before, &OperationState),
        (
            With<CopiesComplete>,
            Without<Saving>,
            Without<Committed>,
            Without<Failure>,
        ),
    >,
    packages: Query<(&ChildOf, &Name, Has<Activated>), With<Package>>,
    mut commands: Commands,
) {
    for (entity, before, state) in &work {
        if *state != OperationState::Running
            || packages
                .iter()
                .any(|(owner, _, active)| owner.parent() == entity && !active)
        {
            continue;
        }
        let mut manifest = before.0.clone();
        for (owner, name, _) in &packages {
            if owner.parent() == entity {
                manifest = mem::take(&mut manifest).with_dotfile_package(name.as_str(), true);
            }
        }
        commands.entity(entity).insert((
            Saving,
            ManifestOnly,
            WriteSpec {
                manifest,
                retain_lease: true,
            },
        ));
    }
}

fn saved(
    work: Query<
        (
            Entity,
            &WriteOutcome,
            Option<&ManifestReceipt>,
            Has<Failure>,
        ),
        With<Saving>,
    >,
    mut commands: Commands,
) {
    for (entity, result, receipt, failed) in &work {
        commands.entity(entity).remove::<(Saving, WriteOutcome)>();
        if receipt.is_some_and(|receipt| ManifestReceiptOps(receipt).published()) {
            commands.entity(entity).insert(ConfigurationPublished);
        }
        match &result.0 {
            Ok(()) if !failed => {
                commands.entity(entity).insert(Committed);
            }
            Ok(()) => {}
            Err(error) => {
                commands.entity(entity).insert(Failure(error.clone()));
            }
        }
    }
}
