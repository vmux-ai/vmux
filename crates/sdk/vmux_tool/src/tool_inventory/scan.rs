use std::mem;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationBundle, OperationRetained, OperationState, OperationTarget};
use vmux_manifest::manifest::FeatureManifest;

use super::{
    ImportSink, Manifest, Observed, PendingToolOperation, Registry, Scan, ScanProvider,
    ScanSnapshot, Selected, Stage,
};
use crate::catalog::{Catalog, Received};
use crate::state::{Provider, ProviderMetadata, ToolsSnapshot};
use crate::storage::{ReadOutcome, ReadSpec, WriteOutcome, WriteSpec};
use crate::{ProviderId, Store, ToolProviderTarget, ToolsManifest};

pub(super) struct ScanPlugin;

impl Plugin for ScanPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (request, load).chain().in_set(Stage::ScanBegin))
            .add_systems(Update, (select, start).chain().in_set(Stage::ScanStart))
            .add_systems(
                Update,
                (commit, finish_commits).chain().in_set(Stage::ScanCommit),
            );
    }
}

fn request(
    mut registry: Query<(Entity, &mut Registry, &mut Catalog, &Store)>,
    providers: Query<(Entity, &ProviderId), With<crate::observation::Handler>>,
    features: Query<&FeatureManifest>,
    scans: Query<(), With<Scan>>,
    tool_operations: Query<&OperationState, With<EntityTarget<Store>>>,
    pending_tool_operations: Query<(), With<PendingToolOperation>>,
    mut commands: Commands,
) {
    let Ok((registry_entity, mut state, mut catalog, store)) = registry.single_mut() else {
        return;
    };
    if !state.dirty
        || !scans.is_empty()
        || tool_operations
            .iter()
            .any(|state| matches!(state, OperationState::Pending | OperationState::Running))
        || !pending_tool_operations.is_empty()
    {
        return;
    }
    let mut metadata = Vec::new();
    for feature in &features {
        for entry in &feature.tool_providers {
            metadata.push(ProviderMetadata {
                provider: Provider::new(entry.id.clone()),
                title: entry.title.clone(),
                title_message_id: entry.title_message_id.clone(),
                route_title: entry.route_title.clone(),
                route_title_message_id: entry.route_title_message_id.clone(),
                short_label: entry.short_label.clone(),
                route: entry.route.clone(),
                rank: entry.rank,
                thumbnails: entry.thumbnails,
                apply: entry.apply,
                brewfile: entry.brewfile,
            });
        }
    }
    metadata.sort_by_key(|entry| entry.rank);
    metadata.dedup_by(|left, right| left.provider == right.provider);
    if catalog.providers != metadata {
        catalog.providers = metadata.clone();
        catalog.revision = catalog.revision.wrapping_add(1);
    }
    let Some(lease) = store.execution.lease() else {
        return;
    };
    let scan = commands
        .spawn((
            Name::new("Tool inventory scan"),
            OperationBundle::named("tool.inventory").running(),
            OperationTarget::new(registry_entity),
            OperationRetained,
            crate::storage::StoreLease { _lease: lease },
            store.clone(),
            ReadSpec { retain_lease: true },
            Scan {
                generation: state.generation,
                refresh_catalogs: state.refresh_catalogs,
            },
            ScanSnapshot(ToolsSnapshot {
                loaded: true,
                root: store.paths.root().to_string_lossy().into_owned(),
                providers: metadata,
                ..Default::default()
            }),
        ))
        .id();
    for (entity, id) in &providers {
        commands.spawn((
            Name::new(format!("Observe {}", id.0.id())),
            ChildOf(scan),
            ToolProviderTarget::new(entity),
            ScanProvider { id: id.0.clone() },
        ));
    }
    state.dirty = false;
    state.refresh_catalogs = false;
}

fn load(
    mut scans: Query<
        (
            Entity,
            &ReadOutcome,
            &OperationState,
            Option<&OperationTarget>,
            &mut ScanSnapshot,
            Option<&ImportSink>,
        ),
        With<Scan>,
    >,
    registry: Query<&ToolsManifest, With<Registry>>,
    mut commands: Commands,
) {
    for (entity, result, state, target, mut snapshot, import) in &mut scans {
        commands.entity(entity).remove::<ReadOutcome>();
        if import.is_none()
            && (*state != OperationState::Running
                || !target.is_some_and(|target| registry.contains(target.entity())))
        {
            commands.entity(entity).despawn();
            continue;
        }
        let manifest = match &result.0 {
            Ok(manifest) => Manifest {
                original: Some(manifest.clone()),
                desired: manifest.clone(),
            },
            Err(error) => {
                if !snapshot.0.error.is_empty() {
                    snapshot.0.error.push('\n');
                }
                snapshot.0.error.push_str(error);
                Manifest {
                    original: None,
                    desired: target
                        .and_then(|target| registry.get(target.entity()).ok())
                        .cloned()
                        .unwrap_or_default(),
                }
            }
        };
        commands.entity(entity).insert(manifest);
    }
}

fn select(
    scans: Query<(Entity, &OperationState), With<Manifest>>,
    pending: Query<
        (
            Entity,
            &ChildOf,
            &ScanProvider,
            Has<crate::observation::Observation>,
            Has<Selected>,
        ),
        Without<Observed>,
    >,
    mut commands: Commands,
) {
    for (entity, state) in &scans {
        let mut selected: Option<(Entity, &ScanProvider)> = None;
        let mut busy = false;
        for (child, parent, provider, observing, chosen) in &pending {
            if parent.parent() != entity {
                continue;
            }
            if observing || chosen {
                busy = true;
                break;
            }
            if *state != OperationState::Running {
                commands.entity(child).despawn();
                continue;
            }
            if selected
                .as_ref()
                .is_none_or(|(_, current)| provider.id < current.id)
            {
                selected = Some((child, provider));
            }
        }
        if !busy && let Some((child, _)) = selected {
            commands.entity(child).insert(Selected);
        }
    }
}

fn start(
    selected: Query<(Entity, &ChildOf, Option<&ToolProviderTarget>, &ScanProvider), With<Selected>>,
    scans: Query<(&Scan, &OperationState)>,
    providers: Query<&ProviderId, With<crate::observation::Handler>>,
    mut commands: Commands,
) {
    for (child, parent, target, accepted) in &selected {
        commands.entity(child).remove::<Selected>();
        let Ok((scan, state)) = scans.get(parent.parent()) else {
            commands.entity(child).despawn();
            continue;
        };
        if *state != OperationState::Running {
            commands.entity(child).despawn();
            continue;
        }
        commands.entity(child).insert((
            crate::observation::Observation,
            OperationRetained,
            OperationBundle::named("tool.provider.observe").running(),
            OperationTarget::new(parent.parent()),
        ));
        let Some(target) = target.filter(|target| {
            providers
                .get(vmux_ecs::EntityTargetOps(**target).entity())
                .is_ok_and(|provider| provider.0 == accepted.id)
        }) else {
            commands.entity(child).insert(crate::observation::Finished {
                error: Some("tool provider is unavailable".into()),
            });
            continue;
        };
        commands.trigger(crate::observation::ObserveProviderRequest {
            entity: vmux_ecs::EntityTargetOps(*target).entity(),
            observation: child,
            refresh_catalogs: scan.refresh_catalogs,
        });
    }
}

fn commit(
    mut scans: Query<
        (
            Entity,
            &Scan,
            Option<&OperationTarget>,
            &OperationState,
            &Store,
            &Manifest,
            &mut ScanSnapshot,
        ),
        (
            Without<WriteSpec>,
            Without<WriteOutcome>,
            Without<ImportSink>,
        ),
    >,
    pending: Query<(
        Entity,
        &ChildOf,
        &ScanProvider,
        Option<&EntityTarget<ProviderId>>,
        Has<Observed>,
    )>,
    providers: Query<&ProviderId>,
    native: Query<&OperationTarget>,
    owners: Query<&EntityTarget<crate::observation::Observation>>,
    mut registry: Query<(&mut Registry, &Store, &mut ToolsManifest)>,
    mut commands: Commands,
) {
    for (entity, scan, target, state, store, manifest, mut snapshot) in &mut scans {
        if pending.iter().any(|(child, parent, _, _, observed)| {
            parent.parent() == entity
                && (!observed
                    || native.iter().any(|t| {
                        let owner = t.entity();
                        owner == child
                            || owners
                                .get(owner)
                                .is_ok_and(|o| vmux_ecs::EntityTargetOps(*o).entity() == child)
                    }))
        }) {
            continue;
        }
        let Some(target) = target else {
            commands.entity(entity).despawn();
            continue;
        };
        let Ok((mut registry, current_store, mut committed)) = registry.get_mut(target.entity())
        else {
            commands.entity(entity).despawn();
            continue;
        };
        if *state != OperationState::Running
            || scan.generation != registry.generation
            || store != current_store
            || pending.iter().any(|(_, parent, provider, target, _)| {
                parent.parent() == entity
                    && target
                        .and_then(|target| {
                            providers
                                .get(vmux_ecs::EntityTargetOps(*target).entity())
                                .ok()
                        })
                        .is_none_or(|current| current.0 != provider.id)
            })
        {
            registry.dirty = true;
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(original) = &manifest.original {
            if original != &manifest.desired {
                commands.entity(entity).insert(WriteSpec {
                    manifest: manifest.desired.clone(),
                    retain_lease: true,
                });
                continue;
            }
            committed.clone_from(&manifest.desired);
        }
        snapshot.0 = ToolsSnapshot::from((mem::take(&mut snapshot.0), &*committed));
        commands.trigger(Received {
            entity: target.entity(),
            snapshot: snapshot.0.clone(),
        });
        commands.entity(entity).despawn();
    }
}

fn finish_commits(
    mut scans: Query<
        (
            Entity,
            &Scan,
            Option<&OperationTarget>,
            &OperationState,
            &Store,
            &Manifest,
            &mut ScanSnapshot,
            &WriteOutcome,
        ),
        Without<ImportSink>,
    >,
    observed: Query<(&ChildOf, &ScanProvider, Option<&EntityTarget<ProviderId>>)>,
    providers: Query<&ProviderId>,
    mut registry: Query<(&mut Registry, &Store, &mut ToolsManifest)>,
    mut commands: Commands,
) {
    for (entity, scan, target, state, store, manifest, mut snapshot, result) in &mut scans {
        commands.entity(entity).despawn();
        let Some(target) = target else {
            continue;
        };
        let Ok((mut registry, current_store, mut committed)) = registry.get_mut(target.entity())
        else {
            continue;
        };
        if *state != OperationState::Running
            || scan.generation != registry.generation
            || store != current_store
            || observed.iter().any(|(parent, provider, target)| {
                parent.parent() == entity
                    && target
                        .and_then(|target| {
                            providers
                                .get(vmux_ecs::EntityTargetOps(*target).entity())
                                .ok()
                        })
                        .is_none_or(|current| current.0 != provider.id)
            })
        {
            registry.dirty = true;
            continue;
        }
        match &result.0 {
            Ok(()) => committed.clone_from(&manifest.desired),
            Err(error) => {
                if !snapshot.0.error.is_empty() {
                    snapshot.0.error.push('\n');
                }
                snapshot.0.error.push_str(&format!("Tools: {error}"));
                if let Some(original) = &manifest.original {
                    committed.clone_from(original);
                }
            }
        }
        snapshot.0 = ToolsSnapshot::from((mem::take(&mut snapshot.0), &*committed));
        commands.trigger(Received {
            entity: target.entity(),
            snapshot: snapshot.0.clone(),
        });
    }
}
