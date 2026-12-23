use bevy::prelude::*;
use vmux_ecs::{OperationState, OperationTarget};
use vmux_job::{JobRequest, JobResult};

use super::{
    Activated, Activating, Before, Committed, ConfigurationPublished, CopiesComplete, Destination,
    Failure, ObservingStaged, Package, Receipt, Saving, Stage, StagedPath, Staging,
};
use vmux_tool::io::{FileIdentity, MovePath, ObservePath};
use vmux_tool::storage::{ManifestOnly, ManifestReceipt, WriteRequest, WriteResult};

pub(super) struct PublishPlugin;

impl Plugin for PublishPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (observe_staged, staged_observed, activate, activated).chain(),
                (save, saved).chain(),
            )
                .chain()
                .in_set(Stage::Publish),
        );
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
                JobRequest(ObservePath { path }),
            ));
        }
    }
}

fn staged_observed(
    packages: Query<(Entity, &ChildOf, &JobResult<ObservePath>), With<ObservingStaged>>,
    mut commands: Commands,
) {
    for (entity, owner, result) in &packages {
        commands
            .entity(entity)
            .remove::<(ObservingStaged, JobResult<ObservePath>)>();
        let metadata = match &result.0 {
            Ok(Ok(facts)) => facts.metadata.as_ref().filter(|metadata| metadata.is_dir()),
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
                continue;
            }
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
        let mut next = None;
        let mut pending = false;
        for (entity, parent, name, _, _, _, _, activating, activated) in &packages {
            if parent.parent() != owner || activated {
                continue;
            }
            if activating {
                pending = true;
                break;
            }
            if next
                .as_ref()
                .is_none_or(|(_, old): &(Entity, String)| name.as_str() < old.as_str())
            {
                next = Some((entity, name.as_str().to_string()));
            }
        }
        if pending {
            continue;
        }
        let Some((entity, _)) = next else {
            continue;
        };
        let (_, _, _, staged, target, identity, receipt, ..) = packages.get(entity).unwrap();
        commands.entity(entity).insert((
            Activating,
            JobRequest(MovePath {
                source: staged.0.clone(),
                target: target.0.clone(),
                expected: identity.clone(),
                receipt: receipt.0.clone(),
            }),
        ));
    }
}

fn activated(
    packages: Query<
        (
            Entity,
            &ChildOf,
            &Receipt,
            Option<&JobResult<MovePath>>,
            Has<JobRequest<MovePath>>,
        ),
        With<Activating>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (entity, parent, receipt, result, requested) in &packages {
        if requested || captures.iter().any(|target| target.entity() == entity) {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Activating, JobResult<MovePath>)>();
        if vmux_tool::io::PathReceiptOps(&receipt.0).changed() {
            commands.entity(entity).insert(Activated);
        }
        match result.map(|result| &result.0) {
            Some(Ok(Ok(_))) => {}
            Some(Ok(Err(error))) | Some(Err(error)) => {
                commands
                    .entity(parent.parent())
                    .insert(Failure(error.clone()));
            }
            None => {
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
                manifest = std::mem::take(&mut manifest).with_dotfile_package(name.as_str(), true);
            }
        }
        commands.entity(entity).insert((
            Saving,
            ManifestOnly,
            WriteRequest {
                manifest,
                retain_lease: true,
            },
        ));
    }
}

fn saved(
    work: Query<(Entity, &WriteResult, Option<&ManifestReceipt>, Has<Failure>), With<Saving>>,
    mut commands: Commands,
) {
    for (entity, result, receipt, failed) in &work {
        commands.entity(entity).remove::<(Saving, WriteResult)>();
        if receipt
            .is_some_and(|receipt| vmux_tool::storage::ManifestReceiptOps(receipt).published())
        {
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
