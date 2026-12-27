use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationBundle, OperationRetained, OperationState, OperationTarget};

use super::{
    ImportOutcome, ImportRejected, ImportSink, ImportWaiting, ImportWitness, Manifest, Observed,
    PendingImport, Registry, Scan, ScanProvider, ScanSnapshot, Stage,
};
use crate::state::ToolsSnapshot;
use crate::storage::{ReadSpec, WriteOutcome, WriteSpec};
use crate::{ToolProviderId, ToolStore, ToolsManifest};

pub(super) struct ImportPlugin;

impl Plugin for ImportPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, route.in_set(crate::ToolOperationRouteSet))
            .add_systems(Update, (start, retire).chain().in_set(Stage::ImportStart))
            .add_systems(
                Update,
                (commit, finish_commits, drain)
                    .chain()
                    .in_set(Stage::ImportCommit),
            );
    }
}

fn route(
    requests: Query<
        (
            Entity,
            &crate::ToolOperationSpec<crate::state::ToolImportRequest>,
            &EntityTarget<ToolProviderId>,
        ),
        Added<EntityTarget<ToolStore>>,
    >,
    providers: Query<
        (),
        (
            With<crate::observation::Handler>,
            With<crate::observation::PackageProvider>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, request, target) in &requests {
        if request.0.value.trim().is_empty()
            && providers.contains(vmux_ecs::EntityTargetOps(*target).entity())
        {
            commands
                .entity(entity)
                .insert((crate::ToolStoreOperation, PendingImport))
                .remove::<crate::ExternalToolOperation>();
        }
    }
}

fn start(
    requests: Query<
        (
            Entity,
            Option<&EntityTarget<ToolStore>>,
            Option<&EntityTarget<ToolProviderId>>,
            &OperationState,
        ),
        (
            With<PendingImport>,
            Without<ImportWaiting>,
            Without<crate::ToolOperationFinished>,
        ),
    >,
    stores: Query<&ToolStore>,
    providers: Query<
        &ToolProviderId,
        (
            With<crate::observation::Handler>,
            With<crate::observation::PackageProvider>,
        ),
    >,
    mut commands: Commands,
) {
    for (requester, store_target, provider_target, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let accepted = match (store_target, provider_target) {
            (Some(store), Some(provider)) => {
                match (
                    stores.get(vmux_ecs::EntityTargetOps(*store).entity()),
                    providers.get(vmux_ecs::EntityTargetOps(*provider).entity()),
                ) {
                    (Ok(captured), Ok(id)) => Some((
                        vmux_ecs::EntityTargetOps(*store).entity(),
                        vmux_ecs::EntityTargetOps(*provider).entity(),
                        captured,
                        id,
                    )),
                    _ => None,
                }
            }
            _ => None,
        };
        let Some((store_entity, provider_entity, store, id)) = accepted else {
            commands
                .entity(requester)
                .insert((
                    crate::ToolOperationFailed("tool import owner is unavailable".into()),
                    crate::ToolOperationFinished,
                ))
                .remove::<PendingImport>();
            continue;
        };
        let Some(lease) = store.execution.lease() else {
            continue;
        };
        let scan = commands
            .spawn((
                Name::new("Import installed tools"),
                OperationBundle::named("tool.inventory.import").running(),
                OperationRetained,
                OperationTarget::new(store_entity),
                store.clone(),
                crate::storage::StoreLease { _lease: lease },
                ReadSpec { retain_lease: true },
                Scan {
                    generation: 0,
                    refresh_catalogs: false,
                },
                ScanSnapshot(ToolsSnapshot {
                    loaded: true,
                    root: store.paths.root().to_string_lossy().into_owned(),
                    ..Default::default()
                }),
                ImportSink {
                    requester,
                    store: store_entity,
                    provider: provider_entity,
                    id: id.0.clone(),
                },
            ))
            .id();
        commands.spawn((
            Name::new("Observe installed tools"),
            ChildOf(scan),
            EntityTarget::<ToolProviderId>::new(provider_entity),
            ScanProvider { id: id.0.clone() },
        ));
        commands.entity(requester).insert((
            ImportWaiting { scan },
            OperationRetained,
            OperationState::Running,
        ));
    }
}

fn retire(
    mut scans: Query<
        (
            Entity,
            &ImportSink,
            &ToolStore,
            Option<&OperationTarget>,
            &mut OperationState,
        ),
        With<Scan>,
    >,
    witness: ImportWitness,
    mut commands: Commands,
) {
    for (entity, sink, store, target, mut state) in &mut scans {
        if *state == OperationState::Running && !witness.valid(entity, sink, store, target) {
            *state = OperationState::Canceled;
            commands
                .entity(entity)
                .insert(ImportRejected("tool import owner changed".into()));
        }
    }
}

fn commit(
    scans: Query<
        (
            Entity,
            &ImportSink,
            &Manifest,
            &OperationState,
            Option<&OperationTarget>,
            &ToolStore,
            &ScanSnapshot,
        ),
        (
            Without<WriteSpec>,
            Without<WriteOutcome>,
            Without<ImportOutcome>,
            Without<ReadSpec>,
        ),
    >,
    pending: Query<(Entity, &ChildOf, Has<Observed>), With<ScanProvider>>,
    native: Query<&OperationTarget>,
    owners: Query<&EntityTarget<crate::observation::Observation>>,
    witness: ImportWitness,
    mut commands: Commands,
) {
    for (entity, sink, manifest, state, target, store, snapshot) in &scans {
        if *state != OperationState::Running
            || !witness.valid(entity, sink, store, target)
            || pending.iter().any(|(child, parent, observed)| {
                parent.parent() == entity
                    && (!observed
                        || native.iter().any(|t| {
                            let owner = t.entity();
                            owner == child
                                || owners
                                    .get(owner)
                                    .is_ok_and(|o| vmux_ecs::EntityTargetOps(*o).entity() == child)
                        }))
            })
        {
            continue;
        }
        if !snapshot.0.error.is_empty() {
            commands
                .entity(entity)
                .insert(ImportOutcome(Err(snapshot.0.error.clone())));
            continue;
        }
        let outcome = ImportOutcome::from((manifest, &sink.id));
        if outcome.0.is_err() || manifest.original.as_ref() == Some(&manifest.desired) {
            commands.entity(entity).insert(outcome);
        } else {
            commands.entity(entity).insert(WriteSpec {
                manifest: manifest.desired.clone(),
                retain_lease: true,
            });
        }
    }
}

fn finish_commits(
    scans: Query<(Entity, &ImportSink, &Manifest, &WriteOutcome), Without<ImportOutcome>>,
    mut commands: Commands,
) {
    for (entity, sink, manifest, result) in &scans {
        let outcome = match &result.0 {
            Ok(()) => ImportOutcome::from((manifest, &sink.id)),
            Err(error) => ImportOutcome(Err(error.clone())),
        };
        commands.entity(entity).insert(outcome);
    }
}

fn drain(
    scans: Query<(
        Entity,
        &ImportSink,
        &ToolStore,
        Option<&OperationTarget>,
        &OperationState,
        Option<&Manifest>,
        Option<&ImportOutcome>,
        Option<&ImportRejected>,
        Has<ReadSpec>,
        Has<WriteSpec>,
    )>,
    pending: Query<(Entity, &ChildOf, Has<Observed>), With<ScanProvider>>,
    native: Query<&OperationTarget>,
    owners: Query<&EntityTarget<crate::observation::Observation>>,
    witness: ImportWitness,
    mut registry: Query<(&mut Registry, &ToolStore, &mut ToolsManifest)>,
    mut changed: MessageWriter<crate::ToolInventoryChanged>,
    mut commands: Commands,
) {
    for (entity, sink, store, target, state, manifest, outcome, rejection, reading, writing) in
        &scans
    {
        if reading
            || writing
            || pending.iter().any(|(child, parent, observed)| {
                parent.parent() == entity
                    && (!observed
                        || native.iter().any(|t| {
                            let owner = t.entity();
                            owner == child
                                || owners
                                    .get(owner)
                                    .is_ok_and(|o| vmux_ecs::EntityTargetOps(*o).entity() == child)
                        }))
            })
        {
            continue;
        }
        let valid = *state == OperationState::Running && witness.valid(entity, sink, store, target);
        if valid && outcome.is_none() {
            continue;
        }
        for (mut registry, current, mut committed) in &mut registry {
            if current != store {
                continue;
            }
            if valid
                && outcome.is_some_and(|outcome| outcome.0.is_ok())
                && let Some(manifest) = manifest
            {
                committed.clone_from(&manifest.desired);
            }
            registry.dirty = true;
            registry.generation = registry.generation.wrapping_add(1);
        }
        let Ok((request_state, _, _, waiting, _)) = witness.requests.get(sink.requester) else {
            commands.entity(entity).despawn();
            continue;
        };
        if waiting.scan != entity {
            commands.entity(entity).despawn();
            continue;
        }
        let mut requester = commands.entity(sink.requester);
        requester.remove::<(ImportWaiting, PendingImport, OperationRetained)>();
        if *request_state == OperationState::Running {
            let result = match (valid, outcome) {
                (true, Some(outcome)) => outcome.0.clone(),
                _ => Err(rejection
                    .map(|error| error.0.clone())
                    .unwrap_or_else(|| "tool import was canceled".into())),
            };
            match result {
                Ok(message) => {
                    requester.insert((
                        crate::package::Published,
                        crate::ToolOperationSucceeded(message),
                    ));
                    changed.write(crate::ToolInventoryChanged(sink.id.clone()));
                }
                Err(error) => {
                    requester.insert(crate::ToolOperationFailed(error));
                }
            }
            requester.insert(crate::ToolOperationFinished);
        }
        commands.entity(entity).despawn();
    }
}
