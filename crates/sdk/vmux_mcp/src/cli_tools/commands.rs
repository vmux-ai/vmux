use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliResult;

use super::{
    DotfileAdoptRequest, DotfileImportRequest, DotfileUnlinkRequest, HomebrewImportRequest,
    NpmImportRequest, Stage, ToolApplyRequest, WaitingAdoption, WaitingAvailable, WaitingBrewfile,
    WaitingDotfiles, WaitingNpm, WaitingPhysical,
};
use crate::dotfiles::{
    AdoptDotfile, AdoptedDotfile, AppliedEnabledDotfiles, ApplyEnabledDotfiles,
    DisableDotfilePackage, DisabledDotfilePackage, ImportAvailableDotfiles, ImportDotfiles,
    ImportedAvailableDotfiles, ImportedDotfiles,
};
use vmux_tool::storage::ReadRequest;
use vmux_tool::{
    ImportBrewfile, ImportNpmManifest, ImportedBrewfile, ImportedNpmManifest, ToolOperationFailed,
    ToolStore, ToolStoreTarget,
};

pub(super) struct CommandCliPlugin;

impl Plugin for CommandCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                execute_apply,
                execute_homebrew_import,
                execute_npm_import,
                execute_dotfile_import,
                execute_adopt,
                execute_unlink,
            )
                .in_set(Stage::Execute),
        )
        .add_systems(
            Update,
            (
                complete_dotfiles,
                complete_available,
                complete_adoption,
                complete_physical,
                complete_imports,
            )
                .chain()
                .in_set(Stage::CompleteCommands),
        );
    }
}

fn execute_apply(requests: Query<Entity, Added<ToolApplyRequest>>, mut commands: Commands) {
    for entity in &requests {
        commands
            .entity(entity)
            .remove::<ToolApplyRequest>()
            .insert((WaitingDotfiles, ApplyEnabledDotfiles));
    }
}

fn execute_homebrew_import(
    requests: Query<(Entity, &HomebrewImportRequest, &ToolStore), Added<HomebrewImportRequest>>,
    mut commands: Commands,
) {
    for (entity, request, store) in &requests {
        let store = commands.spawn((store.clone(), ChildOf(entity))).id();
        commands
            .entity(entity)
            .remove::<HomebrewImportRequest>()
            .insert((
                WaitingBrewfile,
                ImportBrewfile::new(request.0.clone()),
                ToolStoreTarget::new(store),
            ));
    }
}

fn execute_npm_import(
    requests: Query<(Entity, &NpmImportRequest, &ToolStore), Added<NpmImportRequest>>,
    mut commands: Commands,
) {
    for (entity, request, store) in &requests {
        let store = commands.spawn((store.clone(), ChildOf(entity))).id();
        commands
            .entity(entity)
            .remove::<NpmImportRequest>()
            .insert((
                WaitingNpm,
                ImportNpmManifest::new(request.0.clone()),
                ToolStoreTarget::new(store),
            ));
    }
}

fn complete_imports(
    requests: Query<
        (
            Entity,
            Option<&ImportedNpmManifest>,
            Option<&ImportedBrewfile>,
            Option<&ToolOperationFailed>,
            Option<&OperationState>,
        ),
        (
            Or<(With<WaitingNpm>, With<WaitingBrewfile>)>,
            Without<ReadRequest>,
            Without<vmux_tool::storage::WriteRequest>,
            Without<vmux_tool::storage::FileReadRequest>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, npm, brew, failure, state) in &requests {
        let result = if state == Some(&OperationState::Canceled) {
            CliResult(Err("tool operation was canceled".into()))
        } else if let Some(failure) = failure {
            CliResult(Err(failure.0.clone()))
        } else if let Some(npm) = npm {
            println!("imported {} NPM package(s)", npm.packages);
            CliResult::default()
        } else if let Some(brew) = brew {
            println!(
                "imported {} formulae and {} casks",
                brew.formulae, brew.casks
            );
            CliResult::default()
        } else {
            continue;
        };
        commands.entity(entity).insert(result).remove::<(
            WaitingNpm,
            WaitingBrewfile,
            ImportNpmManifest,
            ImportBrewfile,
        )>();
    }
}

fn execute_dotfile_import(
    requests: Query<(Entity, &DotfileImportRequest), Added<DotfileImportRequest>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        let Some(path) = &request.0 else {
            commands
                .entity(entity)
                .remove::<DotfileImportRequest>()
                .insert((WaitingAvailable, ImportAvailableDotfiles));
            continue;
        };
        commands
            .entity(entity)
            .remove::<DotfileImportRequest>()
            .insert((WaitingPhysical, ImportDotfiles::new(path.clone())));
    }
}

fn complete_physical(
    requests: Query<
        (
            Entity,
            Option<&ImportedDotfiles>,
            Option<&ToolOperationFailed>,
            Option<&OperationState>,
            Has<vmux_tool::ToolOperationFinished>,
        ),
        With<WaitingPhysical>,
    >,
    mut commands: Commands,
    work: Query<&crate::dotfile_staging::Work>,
) {
    for (entity, imported, failure, state, finished) in &requests {
        if work.iter().any(|item| item.requester == entity) {
            continue;
        }
        let result = if state == Some(&OperationState::Canceled) {
            CliResult(Err("dotfile import canceled".into()))
        } else if !finished {
            continue;
        } else if let Some(failure) = failure {
            CliResult(Err(failure.0.clone()))
        } else if let Some(imported) = imported {
            println!("imported {} dotfile package(s)", imported.packages);
            CliResult::default()
        } else {
            continue;
        };
        commands
            .entity(entity)
            .insert(result)
            .remove::<(WaitingPhysical, ImportDotfiles, ToolStore)>();
    }
}

fn execute_adopt(
    requests: Query<(Entity, &DotfileAdoptRequest), Added<DotfileAdoptRequest>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        commands
            .entity(entity)
            .remove::<DotfileAdoptRequest>()
            .insert((
                WaitingAdoption,
                AdoptDotfile::new(request.path.clone(), request.package.clone()),
            ));
    }
}

fn complete_adoption(
    requests: Query<
        (
            Entity,
            Option<&AdoptedDotfile>,
            Option<&ToolOperationFailed>,
            Option<&OperationState>,
            Has<vmux_tool::ToolOperationFinished>,
        ),
        With<WaitingAdoption>,
    >,
    mut commands: Commands,
    work: Query<&crate::dotfile_ops::Work>,
) {
    for (entity, adopted, failure, state, finished) in &requests {
        if work.iter().any(|item| item.requester == entity) {
            continue;
        }
        let result = if state == Some(&OperationState::Canceled) {
            CliResult(Err("dotfile adoption canceled".into()))
        } else if !finished {
            continue;
        } else if let Some(failure) = failure {
            CliResult(Err(failure.0.clone()))
        } else if let Some(adopted) = adopted {
            println!("{}", adopted.path.display());
            CliResult::default()
        } else {
            continue;
        };
        commands
            .entity(entity)
            .insert(result)
            .remove::<(WaitingAdoption, AdoptDotfile, ToolStore)>();
    }
}

fn execute_unlink(
    requests: Query<(Entity, &DotfileUnlinkRequest), Added<DotfileUnlinkRequest>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        commands
            .entity(entity)
            .remove::<DotfileUnlinkRequest>()
            .insert((
                WaitingDotfiles,
                DisableDotfilePackage::new(request.0.clone()),
            ));
    }
}

fn complete_dotfiles(
    requests: Query<
        (
            Entity,
            Option<&AppliedEnabledDotfiles>,
            Option<&DisabledDotfilePackage>,
            Option<&ToolOperationFailed>,
            Option<&OperationState>,
            Has<vmux_tool::ToolOperationFinished>,
        ),
        With<WaitingDotfiles>,
    >,
    mut commands: Commands,
    work: Query<&crate::dotfile_ops::Work>,
) {
    for (entity, applied, disabled, failure, state, finished) in &requests {
        if work.iter().any(|item| item.requester == entity) {
            continue;
        }
        let result = if state == Some(&OperationState::Canceled) {
            CliResult(Err("dotfile operation canceled".into()))
        } else if !finished {
            continue;
        } else if let Some(failure) = failure {
            CliResult(Err(failure.0.clone()))
        } else if let Some(applied) = applied {
            println!("linked {} file(s)", applied.files);
            CliResult::default()
        } else if let Some(disabled) = disabled {
            println!("unlinked {} file(s)", disabled.files);
            CliResult::default()
        } else {
            continue;
        };
        commands.entity(entity).insert(result).remove::<(
            WaitingDotfiles,
            ApplyEnabledDotfiles,
            DisableDotfilePackage,
            ToolStore,
        )>();
    }
}

fn complete_available(
    requests: Query<
        (
            Entity,
            Option<&ImportedAvailableDotfiles>,
            Option<&ToolOperationFailed>,
            Option<&OperationState>,
            Has<vmux_tool::ToolOperationFinished>,
        ),
        With<WaitingAvailable>,
    >,
    mut commands: Commands,
    work: Query<&crate::dotfile_ops::Work>,
) {
    for (entity, imported, failure, state, finished) in &requests {
        if work.iter().any(|item| item.requester == entity) {
            continue;
        }
        let result = if state == Some(&OperationState::Canceled) {
            CliResult(Err("dotfile import canceled".into()))
        } else if !finished {
            continue;
        } else if let Some(failure) = failure {
            CliResult(Err(failure.0.clone()))
        } else if let Some(imported) = imported {
            println!("imported {} dotfile package(s)", imported.packages);
            CliResult::default()
        } else {
            continue;
        };
        commands.entity(entity).insert(result).remove::<(
            WaitingAvailable,
            ImportAvailableDotfiles,
            ToolStore,
        )>();
    }
}
