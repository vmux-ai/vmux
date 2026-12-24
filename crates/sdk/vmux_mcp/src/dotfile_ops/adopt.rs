use bevy::prelude::*;
use vmux_ecs::{EntityTarget, Operation, OperationRetained, OperationState, OperationTarget};
use vmux_job::{JobRequest, JobResult};

use super::{
    AdoptHome, AdoptHomePath, AdoptInput, AdoptRoot, AdoptStorePath, Adopting, CapturedAdoptPath,
    CapturedKind, CapturedPackage, Changed, Changing, CleaningPaths, CleanupFailed, ConfigFailure,
    ConfigPublished, ConfigRestored, Enable, Failure, File, LinkState, Loaded, MovementReceipt,
    MovingFile, Mutation, Names, Package, PackageRoot, Ready, Relocated, RestoringConfig,
    ReturnedFile, ReturningFile, Reverted, Reverting, Saving, Selected, Source, Stage, Target,
};
use crate::dotfiles::{AdoptDotfile, DotfileLinkState};
use vmux_tool::ToolStore;
use vmux_tool::io::{
    CleanupPath, FileIdentity, LinkPath, MovePath, ObservePath, PathReceipt, UnlinkPath,
};
use vmux_tool::storage::{ReadRequest, WriteRequest};

pub(super) struct AdoptPlugin;

impl Plugin for AdoptPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, select.in_set(Stage::Select))
            .add_systems(
                Update,
                (observed, selected).chain().in_set(Stage::AdoptInit),
            )
            .add_systems(Update, relocated.in_set(Stage::AdoptRelocated))
            .add_systems(
                Update,
                (return_file, returned_file)
                    .chain()
                    .in_set(Stage::AdoptRollback),
            );
    }
}

fn select(
    work: Query<
        (
            Entity,
            &CapturedAdoptPath,
            &CapturedPackage,
            &ToolStore,
            &OperationState,
        ),
        (
            With<CapturedKind<AdoptDotfile>>,
            With<Loaded>,
            Without<Adopting>,
            Without<Failure>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, adopt_path, package, store, state) in &work {
        if *state != OperationState::Running {
            continue;
        }
        let name = &package.0;
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.starts_with('.')
            || name.contains(['/', '\\'])
        {
            commands
                .entity(entity)
                .insert(Failure("invalid dotfile package name".into()));
            continue;
        }
        let path = match adopt_path.0.strip_prefix("~") {
            Ok(relative) => store.paths.home().join(relative),
            Err(_) => adopt_path.0.clone(),
        };
        commands.entity(entity).insert((
            Adopting,
            Selected,
            Mutation,
            Enable,
            Names(vec![package.0.clone()]),
            JobRequest(ObservePath { path }),
        ));
        commands.spawn((
            Name::new("Adopt home"),
            Operation::bundle("tool.dotfile.home").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            AdoptHome,
            JobRequest(ObservePath {
                path: store.paths.home().to_path_buf(),
            }),
        ));
        commands.spawn((
            Name::new("Adopt root"),
            Operation::bundle("tool.dotfile.root").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            AdoptRoot,
            JobRequest(ObservePath {
                path: store.paths.dotfiles_dir(),
            }),
        ));
    }
}

fn observed(
    work: Query<
        (Entity, &OperationState, &JobResult<ObservePath>),
        (With<CapturedKind<AdoptDotfile>>, With<Adopting>),
    >,
    paths: Query<(
        Entity,
        &ChildOf,
        &JobResult<ObservePath>,
        Has<AdoptHome>,
        Has<AdoptRoot>,
    )>,
    mut commands: Commands,
) {
    for (entity, state, result) in &work {
        let mut home = None;
        let mut root = None;
        for (child, parent, facts, is_home, is_root) in &paths {
            if parent.parent() != entity {
                continue;
            }
            if is_home {
                home = Some((child, facts));
            }
            if is_root {
                root = Some((child, facts));
            }
        }
        let (Some((home_child, home_result)), Some((root_child, root_result))) = (home, root)
        else {
            continue;
        };
        commands.entity(entity).remove::<JobResult<ObservePath>>();
        commands
            .entity(home_child)
            .remove::<JobResult<ObservePath>>();
        commands
            .entity(root_child)
            .remove::<JobResult<ObservePath>>();
        if *state != OperationState::Running {
            continue;
        }
        let home = match &home_result.0 {
            Ok(Ok(facts)) => &facts.path,
            Ok(Err(error)) | Err(error) => {
                commands.entity(entity).insert(Failure(error.clone()));
                continue;
            }
        };
        let root = match &root_result.0 {
            Ok(Ok(facts)) => &facts.path,
            Ok(Err(error)) | Err(error) => {
                commands.entity(entity).insert(Failure(error.clone()));
                continue;
            }
        };
        let facts = match &result.0 {
            Ok(Ok(facts)) => facts,
            Ok(Err(error)) | Err(error) => {
                commands.entity(entity).insert(Failure(error.clone()));
                continue;
            }
        };
        commands.entity(entity).insert((
            AdoptInput,
            facts.clone(),
            AdoptHomePath(home.clone()),
            AdoptStorePath(root.clone()),
        ));
    }
}

fn selected(
    work: Query<
        (
            Entity,
            &CapturedPackage,
            &vmux_tool::io::PathFacts,
            &AdoptHomePath,
            &AdoptStorePath,
            &OperationState,
        ),
        (
            With<CapturedKind<AdoptDotfile>>,
            With<AdoptInput>,
            Without<Ready>,
            Without<Failure>,
        ),
    >,
    files: Query<&ChildOf, With<MovingFile>>,
    mut commands: Commands,
) {
    for (entity, package, facts, home, root, state) in &work {
        if *state != OperationState::Running || files.iter().any(|owner| owner.parent() == entity) {
            continue;
        }
        let home = &home.0;
        let root = &root.0;
        let Some(metadata) = &facts.metadata else {
            commands
                .entity(entity)
                .insert(Failure("adopt source does not exist".into()));
            continue;
        };
        if !metadata.is_file() || facts.path.starts_with(root) {
            commands.entity(entity).insert(Failure(
                "adopt source must be a regular home file outside Tools".into(),
            ));
            continue;
        }
        let Ok(relative) = facts.path.strip_prefix(home) else {
            commands.entity(entity).insert(Failure(
                "adopt source must be inside the accepted home".into(),
            ));
            continue;
        };
        if relative.as_os_str().is_empty() {
            commands
                .entity(entity)
                .insert(Failure("adopt source has no relative path".into()));
            continue;
        }
        let identity = match FileIdentity::from_metadata(metadata) {
            Ok(identity) => identity,
            Err(error) => {
                commands.entity(entity).insert(Failure(error.to_string()));
                continue;
            }
        };
        let root = root.join(&package.0);
        let destination = root.join(relative);
        let package = commands
            .spawn((
                Name::new(package.0.clone()),
                Package,
                PackageRoot(root),
                ChildOf(entity),
            ))
            .id();
        let receipt = PathReceipt::default();
        commands.spawn((
            Name::new("Adopted file"),
            Operation::bundle("tool.dotfile.move").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            EntityTarget::<Package>::new(package),
            File,
            Source(destination.clone()),
            Target(facts.path.clone()),
            identity.clone(),
            LinkState(DotfileLinkState::Missing),
            MovingFile,
            MovementReceipt(receipt.clone()),
            JobRequest(MovePath {
                source: facts.path.clone(),
                target: destination,
                expected: identity,
                receipt,
            }),
        ));
    }
}

fn relocated(
    files: Query<
        (
            Entity,
            &ChildOf,
            &MovementReceipt,
            Option<&JobResult<MovePath>>,
            Has<JobRequest<MovePath>>,
        ),
        With<MovingFile>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (entity, owner, receipt, result, requested) in &files {
        if requested || captures.iter().any(|target| target.entity() == entity) {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(MovingFile, JobResult<MovePath>)>();
        if vmux_tool::io::PathReceiptOps(&receipt.0).changed() {
            commands.entity(entity).insert(Relocated);
        }
        match result.map(|result| &result.0) {
            Some(Ok(Ok(_))) => {
                commands.entity(owner.parent()).insert(Ready);
            }
            Some(Ok(Err(error))) | Some(Err(error)) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
            }
            None => {
                commands
                    .entity(owner.parent())
                    .insert(Failure("native adopt move result is unavailable".into()));
            }
        }
    }
}

fn return_file(
    work: Query<
        (
            Entity,
            Has<ConfigPublished>,
            Has<ConfigRestored>,
            Has<ConfigFailure>,
        ),
        (
            With<CapturedKind<AdoptDotfile>>,
            With<Failure>,
            Without<CleanupFailed>,
            Without<Saving>,
            Without<RestoringConfig>,
            Without<ReadRequest>,
            Without<WriteRequest>,
        ),
    >,
    files: Query<
        (
            Entity,
            &ChildOf,
            &Source,
            &Target,
            &FileIdentity,
            Has<Changed>,
            Has<Reverted>,
        ),
        (
            With<Relocated>,
            Without<MovingFile>,
            Without<ReturningFile>,
            Without<ReturnedFile>,
            Without<Changing>,
            Without<Reverting>,
            Without<CleaningPaths>,
            Without<JobRequest<LinkPath>>,
            Without<JobRequest<UnlinkPath>>,
            Without<JobRequest<CleanupPath>>,
        ),
    >,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (owner, saved, restored, config_failed) in &work {
        if saved && !restored && !config_failed {
            continue;
        }
        for (file, parent, source, target, identity, changed, reverted) in &files {
            if parent.parent() != owner
                || changed && !reverted
                || captures.iter().any(|capture| capture.entity() == file)
            {
                continue;
            }
            commands.entity(file).insert((
                ReturningFile,
                OperationState::Running,
                JobRequest(MovePath {
                    source: source.0.clone(),
                    target: target.0.clone(),
                    expected: identity.clone(),
                    receipt: PathReceipt::default(),
                }),
            ));
        }
    }
}

fn returned_file(
    files: Query<(Entity, &ChildOf, &JobResult<MovePath>), With<ReturningFile>>,
    mut commands: Commands,
) {
    for (entity, owner, result) in &files {
        commands
            .entity(entity)
            .remove::<(ReturningFile, JobResult<MovePath>)>();
        match &result.0 {
            Ok(Ok(_)) => {
                commands.entity(entity).insert(ReturnedFile);
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(owner.parent())
                    .insert(CleanupFailed(error.clone()));
            }
        }
    }
}
