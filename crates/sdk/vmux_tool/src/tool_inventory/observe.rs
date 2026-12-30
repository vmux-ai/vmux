use std::collections::BTreeSet;
use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationState, OperationTarget};

use super::{
    ImportSink, Manifest, Observed, ProjectedCategory, Reconciled, Registry, Scan, ScanProvider,
    ScanSnapshot, Stage,
};
use crate::state::{OperationKind, Status};
use crate::{ProviderId, Store};

pub(super) struct ObservePlugin;

impl Plugin for ObservePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (retire, cancel_io, drain)
                .chain()
                .in_set(Stage::ObserveDrain),
        )
        .add_systems(
            Update,
            (refuse_unhandled, reconcile, project, publish)
                .chain()
                .in_set(Stage::ObservePublish),
        );
    }
}

fn refuse_unhandled(
    requests: Query<
        Entity,
        (
            Added<crate::observation::Observation>,
            Without<crate::observation::Accepted>,
            Without<crate::observation::Finished>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &requests {
        commands
            .entity(entity)
            .insert(crate::observation::Finished {
                error: Some("tool provider did not accept inventory observation".into()),
            });
    }
}

fn retire(
    mut observations: Query<
        (
            Entity,
            &ChildOf,
            Option<&EntityTarget<ProviderId>>,
            &ScanProvider,
            &mut OperationState,
        ),
        (With<crate::observation::Observation>, Without<Scan>),
    >,
    scans: Query<
        (
            &Scan,
            Option<&OperationTarget>,
            &Store,
            &OperationState,
            Has<ImportSink>,
        ),
        With<Scan>,
    >,
    registry: Query<(&Registry, &Store)>,
    stores: Query<&Store>,
    providers: Query<&ProviderId>,
) {
    for (_, parent, provider, accepted, mut state) in &mut observations {
        let valid = match scans.get(parent.parent()) {
            Ok((scan, target, store, state, import)) if *state == OperationState::Running => {
                target.is_some_and(|target| {
                    if import {
                        stores.get(target.entity()).ok() == Some(store)
                    } else {
                        registry
                            .get(target.entity())
                            .is_ok_and(|(registry, current)| {
                                registry.generation == scan.generation && store == current
                            })
                    }
                }) && provider
                    .and_then(|provider| {
                        providers
                            .get(vmux_ecs::EntityTargetOps(*provider).entity())
                            .ok()
                    })
                    .is_some_and(|provider| provider.0 == accepted.id)
            }
            _ => false,
        };
        if !valid {
            *state = OperationState::Canceled;
        }
    }
}

fn cancel_io(
    observations: Query<&OperationState, With<crate::observation::Observation>>,
    mut operations: Query<
        (
            &EntityTarget<crate::observation::Observation>,
            &mut OperationState,
        ),
        Without<crate::observation::Observation>,
    >,
) {
    for (target, mut state) in &mut operations {
        if observations
            .get(vmux_ecs::EntityTargetOps(*target).entity())
            .ok()
            != Some(&OperationState::Running)
        {
            *state = OperationState::Canceled;
        }
    }
}

fn drain(
    observations: Query<
        (Entity, &OperationState),
        (With<crate::observation::Observation>, Without<Observed>),
    >,
    native: Query<&OperationTarget>,
    owners: Query<&EntityTarget<crate::observation::Observation>>,
    mut commands: Commands,
) {
    for (entity, state) in &observations {
        let pending = native.iter().any(|target| {
            let owner = target.entity();
            owner == entity
                || owners
                    .get(owner)
                    .is_ok_and(|o| vmux_ecs::EntityTargetOps(*o).entity() == entity)
        });
        if *state == OperationState::Canceled && !pending {
            commands.entity(entity).insert(Observed);
        }
    }
}

fn reconcile(
    observations: Query<
        (
            Entity,
            &ChildOf,
            &ScanProvider,
            &OperationState,
            &crate::observation::Finished,
        ),
        (Without<Observed>, Without<Reconciled>),
    >,
    facts: Query<
        (
            &ChildOf,
            &crate::observation::Id,
            &crate::observation::Status,
            Has<crate::observation::Package>,
            Has<crate::observation::Dotfile>,
            Has<crate::observation::Discovered>,
        ),
        With<crate::observation::Item>,
    >,
    mut scans: Query<(&mut Manifest, &mut ScanSnapshot)>,
    mut commands: Commands,
) {
    for (entity, parent, provider, state, finished) in &observations {
        if *state != OperationState::Running {
            continue;
        }
        let Ok((mut manifest, mut snapshot)) = scans.get_mut(parent.parent()) else {
            continue;
        };
        if let Some(error) = &finished.error {
            if !snapshot.0.error.is_empty() {
                snapshot.0.error.push('\n');
            }
            snapshot
                .0
                .error
                .push_str(&format!("{}: {error}", provider.id.id()));
            commands.entity(entity).insert(Observed);
            continue;
        }
        for (owner, id, status, package, dotfile, discovered) in &facts {
            if owner.parent() != entity {
                continue;
            }
            if package && matches!(status.0, Status::Installed | Status::Outdated) {
                manifest.desired =
                    mem::take(&mut manifest.desired).with_package(provider.id.id(), &id.0, true);
            }
            if dotfile && discovered {
                manifest.desired =
                    mem::take(&mut manifest.desired).with_dotfile_package(&id.0, true);
            }
        }
        commands.entity(entity).insert(Reconciled);
    }
}

fn project(
    observations: Query<
        (Entity, &ChildOf, &ScanProvider, &OperationState),
        (
            With<Reconciled>,
            Without<ProjectedCategory>,
            Without<Observed>,
        ),
    >,
    facts: Query<
        (
            &ChildOf,
            &crate::observation::Id,
            &Name,
            &crate::observation::Version,
            &crate::observation::Icon,
            &crate::observation::Detail,
            &crate::observation::Status,
            &crate::observation::Operations,
            Option<&crate::observation::Removable>,
            Has<crate::observation::Package>,
            Has<crate::observation::Managed>,
        ),
        With<crate::observation::Item>,
    >,
    scans: Query<&Manifest>,
    mut commands: Commands,
) {
    for (entity, parent, provider, state) in &observations {
        if *state != OperationState::Running {
            continue;
        }
        let Ok(manifest) = scans.get(parent.parent()) else {
            continue;
        };
        let mut items = Vec::new();
        for (
            owner,
            id,
            name,
            version,
            icon,
            detail,
            status,
            operations,
            removable,
            package,
            observed_managed,
        ) in &facts
        {
            if owner.parent() != entity {
                continue;
            }
            let managed = match provider.id.id() {
                "dotfiles" => manifest.desired.dotfiles.packages.contains(&id.0),
                "mcp" => observed_managed,
                _ => manifest
                    .desired
                    .packages
                    .get(provider.id.id())
                    .is_some_and(|packages| packages.iter().any(|package| package == &id.0)),
            };
            let operations = if package {
                crate::observation::Operations::from((
                    status.0,
                    managed,
                    removable.is_some_and(|removable| removable.0),
                ))
                .0
            } else {
                operations.0.clone()
            };
            items.push(crate::state::Item {
                provider: provider.id.clone(),
                id: id.0.clone(),
                name: name.as_str().to_string(),
                version: version.0.clone(),
                icon: icon.0.clone(),
                detail: detail.0.clone(),
                status: status.0,
                managed,
                operations,
            });
        }
        commands
            .entity(entity)
            .insert(ProjectedCategory(crate::state::Category {
                provider: provider.id.clone(),
                items,
            }));
    }
}

fn publish(
    mut observations: Query<
        (
            Entity,
            &ChildOf,
            &OperationState,
            &mut ProjectedCategory,
            Option<&crate::observation::Diagnostics>,
            Option<&EntityTarget<ProviderId>>,
        ),
        Without<Observed>,
    >,
    providers: Query<Has<crate::observation::PackageProvider>>,
    mut scans: Query<(&Manifest, &mut ScanSnapshot)>,
    mut commands: Commands,
) {
    for (entity, parent, state, mut category, diagnostics, target) in &mut observations {
        if *state != OperationState::Running {
            continue;
        }
        let Ok((manifest, mut snapshot)) = scans.get_mut(parent.parent()) else {
            continue;
        };
        let package = target
            .and_then(|target| {
                providers
                    .get(vmux_ecs::EntityTargetOps(*target).entity())
                    .ok()
            })
            .unwrap_or(false);
        if package {
            let managed = manifest
                .desired
                .packages
                .get(category.0.provider.id())
                .into_iter()
                .flatten()
                .cloned()
                .collect::<BTreeSet<_>>();
            for id in managed {
                if category.0.items.iter().any(|item| item.id == id) {
                    continue;
                }
                let provider = category.0.provider.clone();
                category.0.items.push(crate::state::Item {
                    provider,
                    id: id.clone(),
                    name: id,
                    icon: None,
                    version: None,
                    detail: "Declared in tools.ron".into(),
                    status: Status::Missing,
                    managed: true,
                    operations: vec![OperationKind::Install, OperationKind::Forget],
                });
            }
        }
        category.0.items.sort_by(|left, right| {
            left.name
                .to_ascii_lowercase()
                .cmp(&right.name.to_ascii_lowercase())
                .then_with(|| left.name.cmp(&right.name))
        });
        if let Some(diagnostics) = diagnostics {
            for error in &diagnostics.0 {
                if !snapshot.0.error.is_empty() {
                    snapshot.0.error.push('\n');
                }
                snapshot.0.error.push_str(error);
            }
        }
        snapshot.0.categories.push(category.0.clone());
        commands.entity(entity).insert(Observed);
    }
}
