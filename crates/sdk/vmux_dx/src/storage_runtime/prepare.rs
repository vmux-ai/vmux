use std::str;

use super::Anchor;
use super::Capacity;
use super::Captured;
use super::Checked;
use super::Complete;
use super::DecideStep;
use super::Failed;
use super::Missing;
use super::Phase;
use super::Purpose;
use super::PurposeKind;
use super::Received;
use super::RequestKind;
use super::Root;
use super::Spec;
use super::StorageIoJob;
use crate::execution::Failure;
use crate::policy::GIB;
use crate::storage_runtime::jobs::CanonicalPath;
use crate::storage_runtime::jobs::Canonicalize;
use crate::storage_runtime::jobs::Capture;
use crate::storage_runtime::jobs::Inspect;
use crate::storage_runtime::jobs::Io;
use crate::storage_runtime::jobs::PathMetadata;
use crate::storage_runtime::jobs::ToolOutput;
use bevy_app::App;
use bevy_app::PreUpdate;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::Cwd;
use vmux_ecs::OperationBundle;
use vmux_ecs::OperationPolicy;
use vmux_ecs::OperationState;
use vmux_ecs::OperationTarget;

pub(super) struct PreparePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PreparePhase {
    Intake,
    Validate,
}

impl bevy_app::Plugin for PreparePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PreUpdate, cancel)
            .configure_sets(
                Update,
                (PreparePhase::Intake, PreparePhase::Validate)
                    .chain()
                    .in_set(DecideStep::Prepare),
            )
            .add_systems(
                Update,
                (status, initialize, cancel)
                    .chain()
                    .in_set(PreparePhase::Intake),
            )
            .add_systems(
                Update,
                (validate, capacity).chain().in_set(PreparePhase::Validate),
            );
    }
}

fn initialize(
    incoming: Query<(Entity, &Captured), (With<Spec>, Without<Cwd>)>,
    facts: Query<super::queries::FactRow>,
    mut commands: Commands,
) {
    for (entity, captured) in &incoming {
        let Ok(fact) = facts.get(captured.root) else {
            continue;
        };
        let checkout = fact.checkout;
        commands
            .entity(entity)
            .insert((Phase::Target, Cwd(checkout.target.clone())));
        commands.spawn((
            OperationBundle::named("dx.storage.io"),
            OperationTarget::new(entity),
            OperationPolicy::SerializePerTarget,
            Inspect(checkout.target.clone()),
            Purpose::from(PurposeKind::Target),
            Root(entity),
            ChildOf(entity),
        ));
    }
}

fn status(
    outputs: Query<(Entity, &Root, &Purpose, &ToolOutput), Without<Checked>>,
    mut commands: Commands,
) {
    for (entity, root, _, output) in &outputs {
        let success = output.0.status.success();
        if success {
            commands.entity(entity).insert(Checked);
            continue;
        }
        let mut error = Failure::from(output.0.status);
        if !output.0.stderr.is_empty() {
            error = Failure::from((error, String::from_utf8_lossy(&output.0.stderr).trim()));
        }
        commands.entity(root.0).insert(Failed(error));
        commands.entity(entity).despawn();
    }
}

fn validate(
    mut requests: Query<
        (Entity, &Spec, &Captured, &mut Phase, Has<Missing>),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    metadata_receipts: Query<(Entity, &Root, &Purpose, &PathMetadata)>,
    canonical_receipts: Query<(Entity, &Root, &Purpose, &CanonicalPath)>,
    mut commands: Commands,
) {
    for (entity, request, captured, mut phase, is_missing) in &mut requests {
        let Ok(fact) = facts.get(captured.root) else {
            continue;
        };
        let checkout = fact.checkout;
        for (receipt, root, purpose, PathMetadata(metadata)) in &metadata_receipts {
            if root.0 != entity
                || *phase != Phase::Target
                || !(purpose.kind == PurposeKind::Target && purpose.entity.is_none())
            {
                continue;
            }

            let path = match metadata {
                Some(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
                    checkout.target.clone()
                }
                Some(_) => {
                    commands.entity(entity).insert(Failed(Failure::from(
                        "Build storage requires a dedicated, nonsymlink Cargo target directory",
                    )));
                    commands.entity(receipt).despawn();
                    continue;
                }
                None => {
                    let Some(parent) = checkout.target.parent() else {
                        commands
                            .entity(entity)
                            .insert(Failed(Failure::from("Missing target parent")));
                        commands.entity(receipt).despawn();
                        continue;
                    };
                    commands.entity(entity).insert(Missing);
                    parent.to_owned()
                }
            };
            commands.entity(entity).insert(Anchor(path.clone()));
            commands.queue(StorageIoJob {
                job: Canonicalize(path),
                root: entity,
                purpose: Purpose::from(PurposeKind::Canonical),
            });
            *phase = Phase::Canonical;
            commands.entity(receipt).despawn();
        }
        for (receipt, root, purpose, CanonicalPath(path)) in &canonical_receipts {
            if root.0 != entity
                || *phase != Phase::Canonical
                || !(purpose.kind == PurposeKind::Canonical && purpose.entity.is_none())
            {
                continue;
            }

            let canonical = if is_missing {
                let Some(name) = checkout.target.file_name() else {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from("Missing target filename")));
                    commands.entity(receipt).despawn();
                    continue;
                };
                path.join(name)
            } else {
                path.clone()
            };
            if canonical != checkout.target || checkout.root.starts_with(&checkout.target) {
                commands.entity(entity).insert(Failed(Failure::from(
                    "Build storage requires a dedicated, nonsymlink Cargo target directory",
                )));
            } else if matches!(request.kind, RequestKind::Validate) {
                commands.entity(entity).insert(Complete);
            } else {
                *phase = Phase::Capacity;
            }
            commands.entity(receipt).despawn();
        }
    }
}

fn capacity(
    mut requests: Query<
        (Entity, &Spec, &Captured, &mut Phase, Option<&Anchor>),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    output_receipts: Query<(Entity, &Root, &Purpose, &ToolOutput)>,
    pending: Query<(&Root, &Purpose), (With<Io>, Without<Received>)>,
    mut reports: MessageWriter<crate::tui::StorageReported>,
    mut commands: Commands,
) {
    for (entity, request, captured, mut phase, anchor) in &mut requests {
        if !matches!(*phase, Phase::Capacity | Phase::FinalCapacity) {
            continue;
        }
        let Ok(fact) = facts.get(captured.root) else {
            continue;
        };
        let (checkout, settings, storage) = (fact.checkout, fact.settings, fact.storage);
        let mut value = None;
        for (receipt, root, purpose, ToolOutput(output)) in &output_receipts {
            if root.0 != entity
                || !(purpose.kind == PurposeKind::Capacity && purpose.entity.is_none())
            {
                continue;
            }
            let text = match str::from_utf8(&output.stdout) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from(error.to_string())));
                    commands.entity(receipt).despawn();
                    continue;
                }
            };
            if let Some(line) = text.lines().nth(1)
                && let Some(blocks) = line.split_whitespace().nth(3)
                && let Ok(blocks) = blocks.parse::<u64>()
            {
                value = blocks.checked_mul(1024);
            }
            commands.entity(receipt).despawn();
            if value.is_none() {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from("Invalid filesystem capacity")));
            }
        }
        if let Some(value) = value {
            commands.entity(entity).insert(Capacity(value));
            let policy = &storage.policy;
            if *phase == Phase::FinalCapacity {
                *phase = Phase::Reporting;
            } else {
                match request.kind {
                    RequestKind::Check | RequestKind::Guard => {
                        if matches!(request.kind, RequestKind::Check) {
                            let warning = (value < policy.warning).then(|| {
                                format!(
                                    "Build storage: warning, less than {} GiB free",
                                    policy.warning as f64 / GIB as f64
                                )
                            });
                            reports.write(crate::tui::StorageReported {
                                root: captured.root,
                                free_bytes: value,
                                cache_bytes: None,
                                warning,
                                phase: crate::tui::StoragePhase::Check,
                                profile: None,
                            });
                        }
                        if value < policy.minimum {
                            commands.entity(entity).insert(Failed(Failure::from(format!(
                                "Insufficient build space: need {} GiB free; stop unused apps/builds and run vmux cache clean --apply",
                                policy.minimum as f64 / crate::policy::GIB as f64
                            ))));
                        } else {
                            commands.entity(entity).insert(Complete);
                        }
                    }
                    RequestKind::Preflight => *phase = Phase::Tag,
                    _ => *phase = Phase::Tag,
                }
            }
            continue;
        }
        if pending.iter().any(|(root, purpose)| {
            root.0 == entity && (purpose.kind == PurposeKind::Capacity && purpose.entity.is_none())
        }) {
            continue;
        }
        let Some(anchor) = anchor else {
            continue;
        };
        commands.queue(StorageIoJob {
            job: Capture {
                environment: settings.0.clone(),
                directory: checkout.root.clone(),
                program: "df".into(),
                arguments: vec!["-Pk".into(), anchor.0.clone().into_os_string()],
            },
            root: entity,
            purpose: Purpose::from(PurposeKind::Capacity),
        });
    }
}

fn cancel(
    requests: Query<(Entity, &Captured), (With<Spec>, Without<super::Sent>)>,
    parents: Query<&ChildOf>,
    attempts: Query<&crate::Attempt>,
    states: Query<&OperationState>,
    operations: Query<(Entity, &Root), With<Io>>,
    mut commands: Commands,
) {
    for (entity, captured) in &requests {
        let canceled = crate::platform::SignalPending::from(()).0.is_some()
            || !parents
                .get(entity)
                .is_ok_and(|parent| parent.parent() == captured.root)
            || !attempts
                .get(entity)
                .is_ok_and(|attempt| attempt.0 == captured.attempt)
            || !states
                .get(captured.root)
                .is_ok_and(|state| *state == OperationState::Running);
        if !canceled {
            continue;
        }
        commands.entity(entity).insert(Failed(Failure::from(
            crate::platform::SignalPending::from(()).0.unwrap_or(15),
        )));
        for (operation, root) in &operations {
            if root.0 == entity {
                commands.entity(operation).insert(OperationState::Canceled);
            }
        }
    }
}
