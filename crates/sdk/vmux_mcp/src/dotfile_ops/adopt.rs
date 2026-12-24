use bevy::prelude::*;
use vmux_ecs::{EntityTarget, Operation, OperationRetained, OperationState, OperationTarget};
use vmux_job::BlockingTaskFailed;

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
    CleanupPath, FileIdentity, LinkPath, MovePath, MovePathOutcome, ObservePath,
    ObservePathOutcome, PathReceipt, UnlinkPath,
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
            ObservePath { path },
        ));
        commands.spawn((
            Name::new("Adopt home"),
            Operation::bundle("tool.dotfile.home").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            AdoptHome,
            ObservePath {
                path: store.paths.home().to_path_buf(),
            },
        ));
        commands.spawn((
            Name::new("Adopt root"),
            Operation::bundle("tool.dotfile.root").unwrap().running(),
            OperationRetained,
            ChildOf(entity),
            AdoptRoot,
            ObservePath {
                path: store.paths.dotfiles_dir(),
            },
        ));
    }
}

type AdoptingWork<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static OperationState,
        Option<&'static ObservePathOutcome>,
        Option<&'static BlockingTaskFailed<ObservePathOutcome>>,
    ),
    (
        With<CapturedKind<AdoptDotfile>>,
        With<Adopting>,
        Or<(
            With<ObservePathOutcome>,
            With<BlockingTaskFailed<ObservePathOutcome>>,
        )>,
    ),
>;

type AdoptedChildPaths<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        Option<&'static ObservePathOutcome>,
        Option<&'static BlockingTaskFailed<ObservePathOutcome>>,
        Has<AdoptHome>,
        Has<AdoptRoot>,
    ),
    Or<(
        With<ObservePathOutcome>,
        With<BlockingTaskFailed<ObservePathOutcome>>,
    )>,
>;

#[derive(Component)]
struct ObservedPath(vmux_tool::io::PathFacts);

fn observed(work: AdoptingWork<'_, '_>, paths: AdoptedChildPaths<'_, '_>, mut commands: Commands) {
    for (entity, state, outcome, failed) in &work {
        let mut home = None;
        let mut root = None;
        for (child, parent, child_outcome, child_failed, is_home, is_root) in &paths {
            if parent.parent() != entity {
                continue;
            }
            if is_home {
                home = Some((child, child_outcome, child_failed));
            }
            if is_root {
                root = Some((child, child_outcome, child_failed));
            }
        }
        let (
            Some((home_child, home_outcome, home_failed)),
            Some((root_child, root_outcome, root_failed)),
        ) = (home, root)
        else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(ObservePathOutcome, BlockingTaskFailed<ObservePathOutcome>)>();
        commands
            .entity(home_child)
            .remove::<(ObservePathOutcome, BlockingTaskFailed<ObservePathOutcome>)>();
        commands
            .entity(root_child)
            .remove::<(ObservePathOutcome, BlockingTaskFailed<ObservePathOutcome>)>();
        if *state != OperationState::Running {
            continue;
        }
        let home = match (home_outcome, home_failed) {
            (Some(ObservePathOutcome(Ok(facts))), _) => &facts.path,
            (Some(ObservePathOutcome(Err(error))), _) => {
                commands.entity(entity).insert(Failure(error.clone()));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(Failure(failed.error.to_string()));
                continue;
            }
            (None, None) => continue,
        };
        let root = match (root_outcome, root_failed) {
            (Some(ObservePathOutcome(Ok(facts))), _) => &facts.path,
            (Some(ObservePathOutcome(Err(error))), _) => {
                commands.entity(entity).insert(Failure(error.clone()));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(Failure(failed.error.to_string()));
                continue;
            }
            (None, None) => continue,
        };
        let facts = match (outcome, failed) {
            (Some(ObservePathOutcome(Ok(facts))), _) => facts,
            (Some(ObservePathOutcome(Err(error))), _) => {
                commands.entity(entity).insert(Failure(error.clone()));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(Failure(failed.error.to_string()));
                continue;
            }
            (None, None) => continue,
        };
        commands.entity(entity).insert((
            AdoptInput,
            ObservedPath(facts.clone()),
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
            &ObservedPath,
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
    for (entity, package, observed, home, root, state) in &work {
        let facts = &observed.0;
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
            identity,
            LinkState(DotfileLinkState::Missing),
            MovingFile,
            MovementReceipt(receipt.clone()),
            MovePath {
                source: facts.path.clone(),
                target: destination,
                expected: identity,
                receipt,
            },
        ));
    }
}

type MovingFiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static MovementReceipt,
        Option<&'static MovePathOutcome>,
        Option<&'static BlockingTaskFailed<MovePathOutcome>>,
        Has<MovePath>,
    ),
    With<MovingFile>,
>;

fn relocated(
    files: MovingFiles<'_, '_>,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
) {
    for (entity, owner, receipt, outcome, failed, requested) in &files {
        if requested || captures.iter().any(|target| target.entity() == entity) {
            continue;
        }
        commands.entity(entity).remove::<(
            MovingFile,
            MovePathOutcome,
            BlockingTaskFailed<MovePathOutcome>,
        )>();
        if vmux_tool::io::PathReceiptOps(&receipt.0).changed() {
            commands.entity(entity).insert(Relocated);
        }
        match (outcome, failed) {
            (Some(MovePathOutcome(Ok(_))), _) => {
                commands.entity(owner.parent()).insert(Ready);
            }
            (Some(MovePathOutcome(Err(error))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(owner.parent())
                    .insert(Failure(failed.error.to_string()));
            }
            (None, None) => {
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
            Without<LinkPath>,
            Without<UnlinkPath>,
            Without<CleanupPath>,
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
                MovePath {
                    source: source.0.clone(),
                    target: target.0.clone(),
                    expected: *identity,
                    receipt: PathReceipt::default(),
                },
            ));
        }
    }
}

type ReturningFiles<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        Option<&'static MovePathOutcome>,
        Option<&'static BlockingTaskFailed<MovePathOutcome>>,
    ),
    (
        With<ReturningFile>,
        Or<(
            With<MovePathOutcome>,
            With<BlockingTaskFailed<MovePathOutcome>>,
        )>,
    ),
>;

fn returned_file(files: ReturningFiles<'_, '_>, mut commands: Commands) {
    for (entity, owner, outcome, failed) in &files {
        commands.entity(entity).remove::<(
            ReturningFile,
            MovePathOutcome,
            BlockingTaskFailed<MovePathOutcome>,
        )>();
        match (outcome, failed) {
            (Some(MovePathOutcome(Ok(_))), _) => {
                commands.entity(entity).insert(ReturnedFile);
            }
            (Some(MovePathOutcome(Err(error))), _) => {
                commands
                    .entity(owner.parent())
                    .insert(CleanupFailed(error.clone()));
            }
            (None, Some(failed)) => {
                commands
                    .entity(owner.parent())
                    .insert(CleanupFailed(failed.error.to_string()));
            }
            (None, None) => {}
        }
    }
}
