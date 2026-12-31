use std::time::{SystemTime, UNIX_EPOCH};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::CliOutcome;
use vmux_ecs::{Active, Busy, CreatedAt, OperationState};

use super::{
    ActiveStepBundle, Attempt, CheckAfterSave, CheckStep, Checked, CheckedManifest, Download,
    DownloadStep, Downloaded, HandedOff, HandedOffProcess, HandoffStep, Inspected, Installation,
    InstallationPolicy, Lease, Preferences, PublishStep, PublishedArtifact, Release, SaveStep,
    Saved, Step, StepFailed, UpdateSpec,
};
use crate::package::storage::installer::CompletedRelease;

pub(super) struct TransitionsPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ApplyPhase {
    Prepare,
    Install,
}

impl bevy_app::Plugin for TransitionsPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ApplyPhase::Prepare, ApplyPhase::Install)
                .chain()
                .in_set(Step::Apply),
        )
        .add_systems(
            Update,
            (apply_failed, apply_inspected, apply_saved, apply_checked)
                .chain()
                .in_set(ApplyPhase::Prepare),
        )
        .add_systems(
            Update,
            (apply_downloaded, apply_published, apply_handed_off)
                .chain()
                .in_set(ApplyPhase::Install),
        )
        .add_systems(
            Update,
            (select, select_release).chain().in_set(Step::Select),
        );
    }
}

fn apply_failed(
    mut receipts: MessageReader<StepFailed>,
    steps: Query<(&ChildOf, &Attempt), With<Busy>>,
    operations: Query<Entity, (With<UpdateSpec>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for receipt in receipts.read() {
        let Ok((parent, attempt)) = steps.get(receipt.entity) else {
            continue;
        };
        if attempt.0 != receipt.attempt {
            continue;
        }
        let entity = parent.parent();
        if !operations.contains(entity) {
            continue;
        }
        commands.entity(receipt.entity).despawn();
        eprintln!("CLI update failed: {}", receipt.error);
        let state = if crate::platform::SignalPending::from(()).0.is_some() {
            OperationState::Canceled
        } else {
            OperationState::Failed
        };
        commands
            .entity(entity)
            .insert((state, CliOutcome(Ok(receipt.error.code as u8))))
            .remove::<Lease>();
    }
}

fn apply_inspected(
    mut receipts: MessageReader<Inspected>,
    steps: Query<(&ChildOf, &Attempt), With<Busy>>,
    operations: Query<Entity, (With<UpdateSpec>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for receipt in receipts.read() {
        let Ok((parent, attempt)) = steps.get(receipt.entity) else {
            continue;
        };
        if attempt.0 != receipt.attempt {
            continue;
        }
        let entity = parent.parent();
        if !operations.contains(entity) {
            continue;
        }
        commands.entity(receipt.entity).despawn();
        match &receipt.outcome {
            None => {
                commands
                    .entity(entity)
                    .insert((OperationState::Succeeded, CliOutcome::default()));
            }
            Some((preferences, lease)) => {
                commands
                    .entity(entity)
                    .insert((preferences.clone(), Lease(lease.clone())));
            }
        }
    }
}

fn apply_saved(
    mut receipts: MessageReader<Saved>,
    steps: Query<(&ChildOf, &Attempt), With<Busy>>,
    operations: Query<Option<&CheckAfterSave>, (With<UpdateSpec>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for receipt in receipts.read() {
        let Ok((parent, attempt)) = steps.get(receipt.entity) else {
            continue;
        };
        if attempt.0 != receipt.attempt {
            continue;
        }
        let entity = parent.parent();
        let Ok(next) = operations.get(entity) else {
            continue;
        };
        commands.entity(receipt.entity).despawn();
        if next.is_some() {
            commands
                .entity(entity)
                .remove::<CheckAfterSave>()
                .insert(Checked);
        } else {
            println!("CLI update preferences saved");
            commands
                .entity(entity)
                .insert((OperationState::Succeeded, CliOutcome::default()))
                .remove::<Lease>();
        }
    }
}

fn apply_checked(
    mut receipts: MessageReader<CheckedManifest>,
    steps: Query<(&ChildOf, &Attempt), With<Busy>>,
    operations: Query<Entity, (With<UpdateSpec>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for receipt in receipts.read() {
        let Ok((parent, attempt)) = steps.get(receipt.entity) else {
            continue;
        };
        if attempt.0 != receipt.attempt {
            continue;
        }
        let entity = parent.parent();
        if !operations.contains(entity) {
            continue;
        }
        commands.entity(receipt.entity).despawn();
        commands.entity(entity).insert(Release {
            version: receipt.manifest.version.clone(),
        });
        for (platform, download) in &receipt.manifest.cli {
            commands.spawn((
                ChildOf(entity),
                Name::new(platform.clone()),
                CreatedAt(vmux_ecs::UnixMillis::now().0),
                download.clone(),
            ));
        }
    }
}

fn apply_downloaded(
    mut receipts: MessageReader<Downloaded>,
    steps: Query<(&ChildOf, &Attempt), With<Busy>>,
    operations: Query<Entity, (With<UpdateSpec>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for receipt in receipts.read() {
        let Ok((parent, attempt)) = steps.get(receipt.entity) else {
            continue;
        };
        if attempt.0 != receipt.attempt {
            continue;
        }
        let entity = parent.parent();
        if !operations.contains(entity) {
            continue;
        }
        commands.entity(receipt.entity).despawn();
        commands.spawn(ActiveStepBundle::from((
            entity,
            PublishStep(receipt.verified.clone()),
        )));
    }
}

fn apply_published(
    mut receipts: MessageReader<PublishedArtifact>,
    steps: Query<(&ChildOf, &Attempt), With<Busy>>,
    operations: Query<&UpdateSpec, Without<CliOutcome>>,
    mut commands: Commands,
) {
    for receipt in receipts.read() {
        let Ok((parent, attempt)) = steps.get(receipt.entity) else {
            continue;
        };
        if attempt.0 != receipt.attempt {
            continue;
        }
        let entity = parent.parent();
        let Ok(request) = operations.get(entity) else {
            continue;
        };
        commands.entity(receipt.entity).despawn();
        if request.automatic {
            eprintln!("CLI {} installed", receipt.published.version);
            commands.entity(entity).remove::<Lease>();
            commands.spawn(ActiveStepBundle::from((
                entity,
                HandoffStep(receipt.published.clone()),
            )));
        } else {
            println!("CLI {} installed", receipt.published.version);
            if let Err(error) = CompletedRelease::try_from(&receipt.published) {
                eprintln!("CLI update backup retained: {error}");
            }
            commands
                .entity(entity)
                .insert((OperationState::Succeeded, CliOutcome::default()))
                .remove::<Lease>();
            commands.spawn((
                ChildOf(entity),
                Name::new("Standalone CLI"),
                CreatedAt(vmux_ecs::UnixMillis::now().0),
                crate::Artifact(receipt.published.executable.clone()),
                vmux_ecs::Ready,
            ));
        }
    }
}

fn apply_handed_off(
    mut receipts: MessageReader<HandedOffProcess>,
    steps: Query<(&ChildOf, &Attempt), With<Busy>>,
    operations: Query<Entity, (With<UpdateSpec>, Without<CliOutcome>)>,
    mut commands: Commands,
) {
    for receipt in receipts.read() {
        let Ok((parent, attempt)) = steps.get(receipt.entity) else {
            continue;
        };
        if attempt.0 != receipt.attempt {
            continue;
        }
        let entity = parent.parent();
        if !operations.contains(entity) {
            continue;
        }
        commands.entity(receipt.entity).despawn();
        commands.entity(entity).insert((
            HandedOff(receipt.code),
            if receipt.code == 0 {
                OperationState::Succeeded
            } else {
                OperationState::Failed
            },
            CliOutcome(Ok(receipt.code)),
        ));
    }
}

fn select_release(
    operations: Query<
        (
            Entity,
            &UpdateSpec,
            &Installation,
            &Release,
            Option<&Children>,
        ),
        Without<CliOutcome>,
    >,
    steps: Query<Entity, With<Active>>,
    downloads: Query<(&Name, &Download, &ChildOf)>,
    mut commands: Commands,
) {
    for (entity, request, installation, release, children) in &operations {
        if children.is_some_and(|children| children.iter().any(|child| steps.contains(child))) {
            continue;
        }
        let available = match semver::Version::parse(release.version.trim_start_matches('v'))
            .and_then(|candidate| {
                semver::Version::parse(&installation.version).map(|current| {
                    if request.channel.is_some() {
                        candidate != current
                    } else {
                        candidate > current
                    }
                })
            }) {
            Ok(available) => available,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, CliOutcome(Err(error.to_string()))))
                    .remove::<Lease>();
                continue;
            }
        };
        if request.check || !available {
            if request.automatic {
                eprintln!(
                    "CLI release: {} (installed {})",
                    release.version, installation.version
                );
            } else {
                println!(
                    "CLI release: {} (installed {})",
                    release.version, installation.version
                );
            }
            commands
                .entity(entity)
                .insert((OperationState::Succeeded, CliOutcome::default()))
                .remove::<Lease>();
            continue;
        }
        if !InstallationPolicy::from(installation).standalone {
            commands.entity(entity).insert((OperationState::Failed, CliOutcome(Err("Standalone release updates require the DX-only CLI; runtime, build-cache, and app-bundled executables retain their existing update owner".into())))).remove::<Lease>();
            continue;
        }
        let mut selected = None;
        for (name, download, parent) in &downloads {
            if parent.parent() == entity && name.as_str() == installation.platform {
                selected = Some(download.clone());
                break;
            }
        }
        match selected {
            Some(download) => {
                commands.spawn(ActiveStepBundle::from((
                    entity,
                    DownloadStep {
                        version: release.version.clone(),
                        download,
                    },
                )));
                commands.entity(entity).remove::<Release>();
            }
            None => {
                commands
                    .entity(entity)
                    .insert((
                        OperationState::Failed,
                        CliOutcome(Err(format!(
                            "No standalone CLI release for {}",
                            installation.platform
                        ))),
                    ))
                    .remove::<Lease>();
            }
        }
    }
}

fn select(
    operations: Query<
        (
            Entity,
            &UpdateSpec,
            &Installation,
            &Preferences,
            Option<&Children>,
            Option<&Checked>,
            Option<&Release>,
        ),
        Without<CliOutcome>,
    >,
    steps: Query<Entity, With<Active>>,
    mut commands: Commands,
) {
    for (entity, request, _installation, preferences, children, checked, release) in &operations {
        if release.is_some()
            || children.is_some_and(|children| children.iter().any(|child| steps.contains(child)))
        {
            continue;
        }
        if checked.is_some() {
            commands.entity(entity).remove::<Checked>();
            commands.spawn(ActiveStepBundle::from((
                entity,
                CheckStep(preferences.channel),
            )));
            continue;
        }
        let mut updated = preferences.clone();
        if let Some(channel) = request.channel
            && channel != updated.channel
        {
            updated.channel = channel;
            updated.last_check = None;
        }
        if let Some(enabled) = request.enabled {
            updated.enabled = enabled;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let due = updated.enabled
            && updated
                .last_check
                .is_none_or(|checked| now.saturating_sub(checked) >= 3600);
        if request.automatic && !due {
            commands
                .entity(entity)
                .insert((OperationState::Succeeded, CliOutcome::default()))
                .remove::<Lease>();
            continue;
        }
        if request.enabled.is_none() || request.channel.is_some() || request.check {
            updated.last_check = Some(now);
            commands.entity(entity).insert(CheckAfterSave);
        }
        commands.entity(entity).insert(updated.clone());
        commands.spawn(ActiveStepBundle::from((entity, SaveStep(updated))));
    }
}
