use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliOutcome;

use super::{
    PendingDotfileAdopt, PendingDotfileImport, PendingDotfileUnlink, PendingHomebrewImport,
    PendingNpmImport, PendingToolApply, Stage, WaitingAdoption, WaitingAvailable, WaitingBrewfile,
    WaitingDotfiles, WaitingNpm, WaitingPhysical,
};
use crate::dotfiles::{
    AdoptDotfile, AdoptedDotfile, AppliedEnabledDotfiles, ApplyEnabledDotfiles,
    DisableDotfilePackage, DisabledDotfilePackage, ImportAvailableDotfiles, ImportDotfiles,
    ImportedAvailableDotfiles, ImportedDotfiles,
};
use vmux_tool::storage::{PendingFileRead, ReadSpec, WriteSpec};
use vmux_tool::{
    ImportBrewfile, ImportNpmManifest, ImportedBrewfile, ImportedNpmManifest, OperationFailed,
    Store, ToolStoreTarget,
};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum CompletePhase {
    Dotfiles,
    Imports,
}

pub(super) struct CommandCliPlugin;

impl Plugin for CommandCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(execute_apply)
            .add_observer(execute_homebrew_import)
            .add_observer(execute_npm_import)
            .add_observer(execute_dotfile_import)
            .add_observer(execute_adopt)
            .add_observer(execute_unlink)
            .configure_sets(
                Update,
                (CompletePhase::Dotfiles, CompletePhase::Imports)
                    .chain()
                    .in_set(Stage::CompleteCommands),
            )
            .add_systems(
                Update,
                (
                    complete_dotfiles,
                    complete_available,
                    complete_adoption,
                    complete_physical,
                )
                    .chain()
                    .in_set(CompletePhase::Dotfiles),
            )
            .add_systems(Update, complete_imports.in_set(CompletePhase::Imports));
    }
}

fn execute_apply(trigger: On<Add<PendingToolApply>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .try_remove::<PendingToolApply>()
        .try_insert((WaitingDotfiles, ApplyEnabledDotfiles));
}

fn execute_homebrew_import(
    trigger: On<Add<PendingHomebrewImport>>,
    requests: Query<(&PendingHomebrewImport, &Store)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((request, store)) = requests.get(entity) else {
        return;
    };
    let store = commands.spawn((store.clone(), ChildOf(entity))).id();
    commands
        .entity(entity)
        .try_remove::<PendingHomebrewImport>()
        .try_insert((
            WaitingBrewfile,
            ImportBrewfile {
                path: request.0.clone(),
            },
            ToolStoreTarget::new(store),
        ));
}

fn execute_npm_import(
    trigger: On<Add<PendingNpmImport>>,
    requests: Query<(&PendingNpmImport, &Store)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((request, store)) = requests.get(entity) else {
        return;
    };
    let store = commands.spawn((store.clone(), ChildOf(entity))).id();
    commands
        .entity(entity)
        .try_remove::<PendingNpmImport>()
        .try_insert((
            WaitingNpm,
            ImportNpmManifest {
                path: request.0.clone(),
            },
            ToolStoreTarget::new(store),
        ));
}

fn complete_imports(
    requests: Query<
        (
            Entity,
            Option<&ImportedNpmManifest>,
            Option<&ImportedBrewfile>,
            Option<&OperationFailed>,
            Option<&OperationState>,
        ),
        (
            Or<(With<WaitingNpm>, With<WaitingBrewfile>)>,
            Without<ReadSpec>,
            Without<WriteSpec>,
            Without<PendingFileRead>,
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
    trigger: On<Add<PendingDotfileImport>>,
    requests: Query<&PendingDotfileImport>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(request) = requests.get(entity) else {
        return;
    };
    let Some(path) = &request.0 else {
        commands
            .entity(entity)
            .try_remove::<PendingDotfileImport>()
            .try_insert((WaitingAvailable, ImportAvailableDotfiles));
        return;
    };
    commands
        .entity(entity)
        .try_remove::<PendingDotfileImport>()
        .try_insert((WaitingPhysical, ImportDotfiles { path: path.clone() }));
}

fn complete_physical(
    requests: Query<
        (
            Entity,
            Option<&ImportedDotfiles>,
            Option<&OperationFailed>,
            Option<&OperationState>,
            Has<vmux_tool::OperationFinished>,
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
            .remove::<(WaitingPhysical, ImportDotfiles, Store)>();
    }
}

fn execute_adopt(
    trigger: On<Add<PendingDotfileAdopt>>,
    requests: Query<&PendingDotfileAdopt>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(request) = requests.get(entity) else {
        return;
    };
    commands
        .entity(entity)
        .try_remove::<PendingDotfileAdopt>()
        .try_insert((
            WaitingAdoption,
            AdoptDotfile {
                path: request.path.clone(),
                package: request.package.clone(),
            },
        ));
}

fn complete_adoption(
    requests: Query<
        (
            Entity,
            Option<&AdoptedDotfile>,
            Option<&OperationFailed>,
            Option<&OperationState>,
            Has<vmux_tool::OperationFinished>,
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
            .remove::<(WaitingAdoption, AdoptDotfile, Store)>();
    }
}

fn execute_unlink(
    trigger: On<Add<PendingDotfileUnlink>>,
    requests: Query<&PendingDotfileUnlink>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(request) = requests.get(entity) else {
        return;
    };
    commands
        .entity(entity)
        .try_remove::<PendingDotfileUnlink>()
        .try_insert((
            WaitingDotfiles,
            DisableDotfilePackage {
                package: request.0.clone(),
            },
        ));
}

fn complete_dotfiles(
    requests: Query<
        (
            Entity,
            Option<&AppliedEnabledDotfiles>,
            Option<&DisabledDotfilePackage>,
            Option<&OperationFailed>,
            Option<&OperationState>,
            Has<vmux_tool::OperationFinished>,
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
            Store,
        )>();
    }
}

fn complete_available(
    requests: Query<
        (
            Entity,
            Option<&ImportedAvailableDotfiles>,
            Option<&OperationFailed>,
            Option<&OperationState>,
            Has<vmux_tool::OperationFinished>,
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
        commands
            .entity(entity)
            .insert(result)
            .remove::<(WaitingAvailable, ImportAvailableDotfiles, Store)>();
    }
}
