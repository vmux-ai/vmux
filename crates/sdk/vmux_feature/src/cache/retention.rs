use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use uuid::Uuid;
use vmux_ecs::{OperationBundle, Revision};

use super::{
    ApplyPhase, Disable, DurableRevision, Environment, Installation, LastOperation, Phase, Plan,
    Ready, Retained, RetentionAccepted, RetentionData, StagePhase, Store, StoreFailure, Stored,
    WritableStores, Writing,
};
use crate::cache_document::OffRecord;
use crate::flag::{OfflinePolicy, Retention, Snapshot, Source, SubjectKind, Value};
use crate::runtime::Now;
use crate::{Definition, Provider};

pub(super) struct RetentionPlugin;

impl bevy_app::Plugin for RetentionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (detect, memory).chain().in_set(StagePhase::Detect))
            .add_systems(Update, prepare_disable.in_set(StagePhase::Disable))
            .add_systems(Update, apply_disable.in_set(ApplyPhase::Disable));
    }
}

#[derive(Component)]
#[component(immutable)]
struct ObservedOff {
    store: Entity,
    record: OffRecord,
}

type MemoryRecords<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Name,
        &'static Environment,
        &'static Installation,
        &'static mut Revision,
        &'static DurableRevision,
        &'static ChildOf,
    ),
    (With<Retained>, Without<Provider>),
>;

type SavedDisables<'w, 's> = Query<
    'w,
    's,
    (
        &'static Name,
        &'static Environment,
        &'static Installation,
        &'static mut DurableRevision,
        &'static ChildOf,
    ),
    With<Retained>,
>;

fn detect(
    definitions: Query<(Entity, &ChildOf, &Definition)>,
    data: RetentionData,
    stores: Query<(), (With<Ready>, Without<StoreFailure>)>,
    now: Res<Now>,
    mut commands: Commands,
) {
    for (evaluation, owner, definition) in &definitions {
        let Ok((environment, revision, generation, lease, binding)) =
            data.providers.get(owner.parent())
        else {
            continue;
        };
        if !stores.contains(binding.store)
            || !lease.available
            || generation.0 != lease.generation
            || now.0 >= lease.valid_until
        {
            continue;
        }
        let Ok(source) = data.sources.get(definition.source) else {
            continue;
        };
        let Some(declaration) = source.flags.get(definition.index) else {
            continue;
        };
        if declaration.offline != OfflinePolicy::RetainOff {
            continue;
        }
        let Ok(context) = data.contexts.get(definition.scope) else {
            continue;
        };
        if context.subject.kind != SubjectKind::Installation
            || context.subject.key != binding.installation
        {
            continue;
        }
        let mut configuration = None;
        for (key, provider, value) in &data.configurations {
            if provider.parent() == owner.parent() && key.as_str() == declaration.key {
                configuration = Some(value);
                break;
            }
        }
        let Some(configuration) = configuration else {
            continue;
        };
        let snapshot = Snapshot {
            environment: environment.as_str().into(),
            revision: revision.0,
            issued_at: lease.issued_at,
            valid_until: lease.valid_until,
            source: lease.source,
        };
        let Ok(decision) = declaration.decide(
            context,
            Some(configuration),
            Some(&snapshot),
            None,
            Retention::absent(),
            now.0,
        ) else {
            continue;
        };
        if decision.value != Value::Boolean(false)
            || !matches!(decision.details.source, Source::Cloud | Source::Cache)
        {
            continue;
        }
        commands.entity(evaluation).insert(ObservedOff {
            store: binding.store,
            record: OffRecord {
                environment: environment.as_str().into(),
                installation: binding.installation.clone(),
                flag: declaration.key.clone(),
                revision: revision.0,
            },
        });
    }
}

fn memory(
    observations: Query<(Entity, &ObservedOff)>,
    mut records: MemoryRecords,
    pending: Query<(&ChildOf, &Disable)>,
    mut commands: Commands,
) {
    let mut max_revisions: HashMap<(Entity, &str, &str, &str), u64> = HashMap::new();
    for (_, observed) in &observations {
        let key = (
            observed.store,
            observed.record.environment.as_str(),
            observed.record.installation.as_str(),
            observed.record.flag.as_str(),
        );
        max_revisions
            .entry(key)
            .and_modify(|revision| *revision = (*revision).max(observed.record.revision))
            .or_insert(observed.record.revision);
    }
    let mut spawned = HashSet::new();
    let mut queued = HashSet::new();
    for (evaluation, observed) in &observations {
        commands.entity(evaluation).remove::<ObservedOff>();
        let key = (
            observed.store,
            observed.record.environment.as_str(),
            observed.record.installation.as_str(),
            observed.record.flag.as_str(),
        );
        let batch_revision = max_revisions[&key];
        let mut durable = 0;
        let mut effective_revision = batch_revision;
        let mut found = false;
        for (entity, flag_key, namespace, installation, mut current, saved, parent) in &mut records
        {
            if parent.parent() == observed.store
                && flag_key.as_str() == observed.record.flag
                && namespace.0 == observed.record.environment
                && installation.0 == observed.record.installation
            {
                current.0 = current.0.max(batch_revision);
                effective_revision = current.0;
                durable = saved.0;
                found = true;
                let _ = entity;
                break;
            }
        }
        if !found && spawned.insert(key) {
            commands.spawn((
                Name::new(observed.record.flag.clone()),
                ChildOf(observed.store),
                Retained,
                Environment(observed.record.environment.clone()),
                Installation(observed.record.installation.clone()),
                Revision(batch_revision),
                DurableRevision(0),
            ));
        }
        commands
            .entity(evaluation)
            .insert(Retention::off(effective_revision));
        if durable >= batch_revision || !queued.insert(key) {
            continue;
        }
        if pending.iter().any(|(owner, pending)| {
            owner.parent() == observed.store
                && pending.record.flag == observed.record.flag
                && pending.record.environment == observed.record.environment
                && pending.record.installation == observed.record.installation
                && pending.record.revision >= batch_revision
        }) {
            continue;
        }
        commands.spawn((
            OperationBundle::named("flags.cache.disable"),
            ChildOf(observed.store),
            Disable {
                evaluation,
                record: OffRecord {
                    environment: observed.record.environment.clone(),
                    installation: observed.record.installation.clone(),
                    flag: observed.record.flag.clone(),
                    revision: batch_revision,
                },
            },
        ));
    }
}

fn prepare_disable(
    operations: Query<(Entity, &ChildOf, &Disable), Without<Plan>>,
    stores: WritableStores,
    stored: Stored,
    mut commands: Commands,
) {
    for (entity, owner, disable) in &operations {
        let store = owner.parent();
        if !stores.contains(store) {
            continue;
        }
        let mut envelope = match stored.envelope(store) {
            Ok(envelope) => envelope,
            Err(error) => {
                commands.entity(store).insert(StoreFailure(error));
                continue;
            }
        };
        let Some(sequence) = envelope.sequence.checked_add(1) else {
            commands
                .entity(store)
                .insert(StoreFailure("cache sequence is exhausted".into()));
            continue;
        };
        let operation = Uuid::new_v4();
        envelope.sequence = sequence;
        envelope.operation = Some(operation);
        envelope.retained.retain(|record| {
            record.environment != disable.record.environment
                || record.installation != disable.record.installation
                || record.flag != disable.record.flag
        });
        envelope.retained.push(disable.record.clone());
        let bytes = match Vec::<u8>::try_from(&envelope) {
            Ok(bytes) => bytes,
            Err(error) => {
                commands.entity(store).insert(StoreFailure(error));
                continue;
            }
        };
        let fingerprint = Sha256::digest(&bytes).into();
        commands.entity(entity).insert((
            Plan {
                operation,
                sequence,
                bytes: Arc::from(bytes),
                fingerprint,
                envelope,
            },
            Phase::Write,
        ));
        commands.entity(store).insert(Writing(entity));
        break;
    }
}

fn apply_disable(
    operations: Query<(Entity, &ChildOf, &Plan, &Phase, &Disable)>,
    stores: Query<&Writing, With<Store>>,
    mut records: SavedDisables,
    mut accepted: MessageWriter<RetentionAccepted>,
    mut commands: Commands,
) {
    for (entity, owner, plan, phase, disable) in &operations {
        if *phase != Phase::Accepted
            || plan.envelope.sequence != plan.sequence
            || plan.envelope.operation != Some(plan.operation)
        {
            continue;
        }
        let store = owner.parent();
        if !stores.get(store).is_ok_and(|writing| writing.0 == entity) {
            continue;
        }
        for (key, environment, installation, mut durable, owner) in &mut records {
            if owner.parent() == store
                && key.as_str() == disable.record.flag
                && environment.0 == disable.record.environment
                && installation.0 == disable.record.installation
            {
                durable.0 = durable.0.max(disable.record.revision);
                break;
            }
        }
        commands
            .entity(store)
            .insert((Revision(plan.sequence), LastOperation(Some(plan.operation))))
            .remove::<Writing>();
        accepted.write(RetentionAccepted {
            evaluation: disable.evaluation,
            operation: plan.operation,
            revision: disable.record.revision,
        });
        commands.entity(entity).despawn();
    }
}
