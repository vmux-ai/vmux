use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliOutcome;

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
        app.add_observer(execute_apply)
            .add_observer(execute_homebrew_import)
            .add_observer(execute_npm_import)
            .add_observer(execute_dotfile_import)
            .add_observer(execute_adopt)
            .add_observer(execute_unlink)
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

fn execute_apply(trigger: On<Add<ToolApplyRequest>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .try_remove::<ToolApplyRequest>()
        .try_insert((WaitingDotfiles, ApplyEnabledDotfiles));
}

fn execute_homebrew_import(
    trigger: On<Add<HomebrewImportRequest>>,
    requests: Query<(&HomebrewImportRequest, &ToolStore)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((request, store)) = requests.get(entity) else {
        return;
    };
    let store = commands.spawn((store.clone(), ChildOf(entity))).id();
    commands
        .entity(entity)
        .try_remove::<HomebrewImportRequest>()
        .try_insert((
            WaitingBrewfile,
            ImportBrewfile::new(request.0.clone()),
            ToolStoreTarget::new(store),
        ));
}

fn execute_npm_import(
    trigger: On<Add<NpmImportRequest>>,
    requests: Query<(&NpmImportRequest, &ToolStore)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((request, store)) = requests.get(entity) else {
        return;
    };
    let store = commands.spawn((store.clone(), ChildOf(entity))).id();
    commands
        .entity(entity)
        .try_remove::<NpmImportRequest>()
        .try_insert((
            WaitingNpm,
            ImportNpmManifest::new(request.0.clone()),
            ToolStoreTarget::new(store),
        ));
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
            CliOutcome(Err("tool operation was canceled".into()))
        } else if let Some(failure) = failure {
            CliOutcome(Err(failure.0.clone()))
        } else if let Some(npm) = npm {
            println!("imported {} NPM package(s)", npm.packages);
            CliOutcome::default()
        } else if let Some(brew) = brew {
            println!(
                "imported {} formulae and {} casks",
                brew.formulae, brew.casks
            );
            CliOutcome::default()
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
    trigger: On<Add<DotfileImportRequest>>,
    requests: Query<&DotfileImportRequest>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(request) = requests.get(entity) else {
        return;
    };
    let Some(path) = &request.0 else {
        commands
            .entity(entity)
            .try_remove::<DotfileImportRequest>()
            .try_insert((WaitingAvailable, ImportAvailableDotfiles));
        return;
    };
    commands
        .entity(entity)
        .try_remove::<DotfileImportRequest>()
        .try_insert((WaitingPhysical, ImportDotfiles::new(path.clone())));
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
            CliOutcome(Err("dotfile import canceled".into()))
        } else if !finished {
            continue;
        } else if let Some(failure) = failure {
            CliOutcome(Err(failure.0.clone()))
        } else if let Some(imported) = imported {
            println!("imported {} dotfile package(s)", imported.packages);
            CliOutcome::default()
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
    trigger: On<Add<DotfileAdoptRequest>>,
    requests: Query<&DotfileAdoptRequest>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(request) = requests.get(entity) else {
        return;
    };
    commands
        .entity(entity)
        .try_remove::<DotfileAdoptRequest>()
        .try_insert((
            WaitingAdoption,
            AdoptDotfile::new(request.path.clone(), request.package.clone()),
        ));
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
            CliOutcome(Err("dotfile adoption canceled".into()))
        } else if !finished {
            continue;
        } else if let Some(failure) = failure {
            CliOutcome(Err(failure.0.clone()))
        } else if let Some(adopted) = adopted {
            println!("{}", adopted.path.display());
            CliOutcome::default()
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
    trigger: On<Add<DotfileUnlinkRequest>>,
    requests: Query<&DotfileUnlinkRequest>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(request) = requests.get(entity) else {
        return;
    };
    commands
        .entity(entity)
        .try_remove::<DotfileUnlinkRequest>()
        .try_insert((
            WaitingDotfiles,
            DisableDotfilePackage::new(request.0.clone()),
        ));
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
            CliOutcome(Err("dotfile operation canceled".into()))
        } else if !finished {
            continue;
        } else if let Some(failure) = failure {
            CliOutcome(Err(failure.0.clone()))
        } else if let Some(applied) = applied {
            println!("linked {} file(s)", applied.files);
            CliOutcome::default()
        } else if let Some(disabled) = disabled {
            println!("unlinked {} file(s)", disabled.files);
            CliOutcome::default()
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
            CliOutcome(Err("dotfile import canceled".into()))
        } else if !finished {
            continue;
        } else if let Some(failure) = failure {
            CliOutcome(Err(failure.0.clone()))
        } else if let Some(imported) = imported {
            println!("imported {} dotfile package(s)", imported.packages);
            CliOutcome::default()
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
