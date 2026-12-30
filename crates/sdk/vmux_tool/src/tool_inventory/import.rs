use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_ecs::{
    EntityTarget, EntityTargetOps, OperationBundle, OperationRetained, OperationState,
    OperationTarget,
};

use super::{
    ImportOutcome, ImportRejected, ImportSink, ImportWaiting, Manifest, Observed, PendingImport,
    Registry, Scan, ScanProvider, ScanSnapshot, Stage,
};
use crate::observation::{Handler, Observation, PackageProvider};
use crate::package::Published;
use crate::state::{ImportRequest, ToolsSnapshot};
use crate::storage::{ReadSpec, StoreLease, WriteOutcome, WriteSpec};
use crate::{
    ExternalToolOperation, InventoryChanged, OperationFailed, OperationFinished, OperationSpec,
    OperationSucceeded, ProviderId, Store, StoreOperation, ToolsManifest,
};

#[derive(QueryData)]
struct ImportRequestQuery {
    state: &'static OperationState,
    store: Option<&'static EntityTarget<Store>>,
    provider: Option<&'static EntityTarget<ProviderId>>,
    waiting: &'static ImportWaiting,
    finished: Has<OperationFinished>,
}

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
            &OperationSpec<ImportRequest>,
            &EntityTarget<ProviderId>,
        ),
        Added<EntityTarget<Store>>,
    >,
    providers: Query<(), (With<Handler>, With<PackageProvider>)>,
    mut commands: Commands,
) {
    for (entity, request, target) in &requests {
        if request.0.value.trim().is_empty()
            && providers.contains(EntityTargetOps(*target).entity())
        {
            commands
                .entity(entity)
                .insert((StoreOperation, PendingImport))
                .remove::<ExternalToolOperation>();
        }
    }
}

fn start(
    requests: Query<
        (
            Entity,
            Option<&EntityTarget<Store>>,
            Option<&EntityTarget<ProviderId>>,
            &OperationState,
        ),
        (
            With<PendingImport>,
            Without<ImportWaiting>,
            Without<OperationFinished>,
        ),
    >,
    stores: Query<&Store>,
    providers: Query<&ProviderId, (With<Handler>, With<PackageProvider>)>,
    mut commands: Commands,
) {
    for (requester, store_target, provider_target, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let accepted = match (store_target, provider_target) {
            (Some(store), Some(provider)) => {
                match (
                    stores.get(EntityTargetOps(*store).entity()),
                    providers.get(EntityTargetOps(*provider).entity()),
                ) {
                    (Ok(captured), Ok(id)) => Some((
                        EntityTargetOps(*store).entity(),
                        EntityTargetOps(*provider).entity(),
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
                    OperationFailed("tool import owner is unavailable".into()),
                    OperationFinished,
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
                StoreLease { _lease: lease },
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
            EntityTarget::<ProviderId>::new(provider_entity),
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
            &Store,
            Option<&OperationTarget>,
            &mut OperationState,
        ),
        With<Scan>,
    >,
    requests: Query<ImportRequestQuery, Without<Scan>>,
    stores: Query<&Store>,
    providers: Query<&ProviderId, (With<Handler>, With<PackageProvider>)>,
    mut commands: Commands,
) {
    for (entity, sink, store, target, mut state) in &mut scans {
        if *state != OperationState::Running {
            continue;
        }
        let valid = requests.get(sink.requester).is_ok_and(|req| {
            *req.state == OperationState::Running
                && !req.finished
                && req.waiting.scan == entity
                && req
                    .store
                    .is_some_and(|s| EntityTargetOps(*s).entity() == sink.store)
                && req
                    .provider
                    .is_some_and(|p| EntityTargetOps(*p).entity() == sink.provider)
                && target.is_some_and(|t| t.entity() == sink.store)
                && stores.get(sink.store).ok() == Some(store)
                && providers.get(sink.provider).is_ok_and(|p| p.0 == sink.id)
        });
        if !valid {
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
            &Store,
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
    owners: Query<&EntityTarget<Observation>>,
    requests: Query<ImportRequestQuery, Without<Scan>>,
    stores: Query<&Store>,
    providers: Query<&ProviderId, (With<Handler>, With<PackageProvider>)>,
    mut commands: Commands,
) {
    for (entity, sink, manifest, state, target, store, snapshot) in &scans {
        let valid = *state == OperationState::Running
            && requests.get(sink.requester).is_ok_and(|req| {
                *req.state == OperationState::Running
                    && !req.finished
                    && req.waiting.scan == entity
                    && req
                        .store
                        .is_some_and(|s| EntityTargetOps(*s).entity() == sink.store)
                    && req
                        .provider
                        .is_some_and(|p| EntityTargetOps(*p).entity() == sink.provider)
                    && target.is_some_and(|t| t.entity() == sink.store)
                    && stores.get(sink.store).ok() == Some(store)
                    && providers.get(sink.provider).is_ok_and(|p| p.0 == sink.id)
            });
        if !valid
            || pending.iter().any(|(child, parent, observed)| {
                parent.parent() == entity
                    && (!observed
                        || native.iter().any(|t| {
                            let owner = t.entity();
                            owner == child
                                || owners
                                    .get(owner)
                                    .is_ok_and(|o| EntityTargetOps(*o).entity() == child)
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
        &Store,
        Option<&OperationTarget>,
        &OperationState,
        Option<&Manifest>,
        Option<&ImportOutcome>,
        Option<&ImportRejected>,
        Has<ReadSpec>,
        Has<WriteSpec>,
    )>,
    pending: Query<(Entity, &ChildOf, Has<Observed>), With<ScanProvider>>,
    targets: Query<
        (Option<&OperationTarget>, Option<&EntityTarget<Observation>>),
        Or<(With<OperationTarget>, With<EntityTarget<Observation>>)>,
    >,
    requests: Query<ImportRequestQuery, Without<Scan>>,
    mut stores: Query<(&Store, Option<(&mut Registry, &mut ToolsManifest)>)>,
    providers: Query<&ProviderId, (With<Handler>, With<PackageProvider>)>,
    mut changed: MessageWriter<InventoryChanged>,
    mut commands: Commands,
) {
    for (entity, sink, store, target, state, manifest, outcome, rejection, reading, writing) in
        &scans
    {
        let has_pending = pending.iter().any(|(child, parent, observed)| {
            parent.parent() == entity
                && (!observed
                    || targets.iter().any(|(t, _)| {
                        t.is_some_and(|t| {
                            let owner = t.entity();
                            owner == child
                                || targets
                                    .get(owner)
                                    .ok()
                                    .and_then(|(_, o)| o)
                                    .is_some_and(|o| EntityTargetOps(*o).entity() == child)
                        })
                    }))
        });
        if reading || writing || has_pending {
            continue;
        }
        let valid = *state == OperationState::Running
            && requests.get(sink.requester).is_ok_and(|req| {
                *req.state == OperationState::Running
                    && !req.finished
                    && req.waiting.scan == entity
                    && req
                        .store
                        .is_some_and(|s| EntityTargetOps(*s).entity() == sink.store)
                    && req
                        .provider
                        .is_some_and(|p| EntityTargetOps(*p).entity() == sink.provider)
                    && target.is_some_and(|t| t.entity() == sink.store)
                    && stores.get(sink.store).ok().map(|(s, _)| s) == Some(store)
                    && providers.get(sink.provider).is_ok_and(|p| p.0 == sink.id)
            });
        if valid && outcome.is_none() {
            continue;
        }
        for (current, entry) in &mut stores {
            if current != store {
                continue;
            }
            if let Some((mut registry, mut committed)) = entry {
                if valid
                    && outcome.is_some_and(|outcome| outcome.0.is_ok())
                    && let Some(manifest) = manifest
                {
                    committed.clone_from(&manifest.desired);
                }
                registry.dirty = true;
                registry.generation = registry.generation.wrapping_add(1);
            }
        }
        let Ok(req) = requests.get(sink.requester) else {
            commands.entity(entity).despawn();
            continue;
        };
        if req.waiting.scan != entity {
            commands.entity(entity).despawn();
            continue;
        }
        let mut requester = commands.entity(sink.requester);
        requester.remove::<(ImportWaiting, PendingImport, OperationRetained)>();
        if *req.state == OperationState::Running {
            let result = match (valid, outcome) {
                (true, Some(outcome)) => outcome.0.clone(),
                _ => Err(rejection
                    .map(|error| error.0.clone())
                    .unwrap_or_else(|| "tool import was canceled".into())),
            };
            match result {
                Ok(message) => {
                    requester.insert((Published, OperationSucceeded(message)));
                    changed.write(InventoryChanged(sink.id.clone()));
                }
                Err(error) => {
                    requester.insert(OperationFailed(error));
                }
            }
            requester.insert(OperationFinished);
        }
        commands.entity(entity).despawn();
    }
}
