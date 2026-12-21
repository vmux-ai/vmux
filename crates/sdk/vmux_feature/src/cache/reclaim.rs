use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use uuid::Uuid;
use vmux_ecs::{OperationBundle, Revision};

use super::{
    Abandoned, Binding, DurableRevision, Environment, Installation, Plan, Ready, Retained,
    RetentionData, StagePhase, StoreFailure, Stored, WritableStores, Writing,
};
use crate::cache_document::{ClearJournal, OffRecord, SavedSnapshot};
use crate::flag::{Context, OfflinePolicy, Retention, Snapshot, Source, SubjectKind, Value};
use crate::runtime::Now;
use crate::{Definition, Provider};

pub(super) struct ReclaimPlugin;

impl bevy_app::Plugin for ReclaimPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (propose_clear, invalidate_clear)
                .chain()
                .in_set(StagePhase::ClearPropose),
        )
        .add_systems(Update, prepare_clear.in_set(StagePhase::ClearPrepare));
    }
}

#[derive(Component)]
#[component(immutable)]
pub(super) struct Clear {
    pub(super) evaluation: Entity,
    pub(super) record: Entity,
    pub(super) retained_revision: u64,
    pub(super) approval: ClearApproval,
    pub(super) permit: Arc<AtomicBool>,
}

#[derive(PartialEq)]
pub(super) struct ClearApproval {
    pub(super) provider: Entity,
    pub(super) generation: u64,
    pub(super) credential: Entity,
    pub(super) credential_revision: u64,
    pub(super) declaration: Entity,
    pub(super) index: usize,
    pub(super) scope: Entity,
    pub(super) context: Context,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(super) binding: Binding,
    pub(super) document: crate::snapshot::Document,
    pub(super) flag: String,
}

#[derive(Component)]
pub(super) struct ClearCommitted;

#[derive(SystemParam)]
pub(super) struct ClearAuthority<'w, 's> {
    data: RetentionData<'w, 's>,
    definitions: Query<'w, 's, (&'static Definition, &'static ChildOf)>,
    authorizations: Query<
        'w,
        's,
        (
            &'static crate::http::CredentialSource,
            &'static crate::http::Authentication,
        ),
    >,
    credentials: Query<'w, 's, (&'static crate::http::Credential, &'static Revision)>,
}

impl ClearAuthority<'_, '_> {
    pub(super) fn approval(&self, evaluation: Entity, now: u64) -> Option<ClearApproval> {
        let (definition, owner) = self.definitions.get(evaluation).ok()?;
        let provider = owner.parent();
        let (environment, revision, generation, lease, binding) =
            self.data.providers.get(provider).ok()?;
        let (source, proof) = self.authorizations.get(provider).ok()?;
        let (credential, credential_revision) = self.credentials.get(source.0).ok()?;
        let context = self.data.contexts.get(definition.scope).ok()?;
        if !lease.available
            || lease.source != Source::Cloud
            || lease.generation != generation.0
            || now >= lease.valid_until
            || crate::http::CredentialOps(credential).expires_at() <= now
            || crate::http::CredentialOps(credential).environment() != environment.as_str()
            || proof.source != source.0
            || proof.source_revision != credential_revision.0
            || proof.generation != generation.0
            || proof.revision != revision.0
            || !proof
                .contexts
                .iter()
                .any(|captured| captured.scope == definition.scope && captured.context == *context)
            || context.subject.kind != SubjectKind::Installation
            || context.subject.key != binding.installation
        {
            return None;
        }
        if let Some(Value::String(account)) =
            context.attributes.get(&crate::flag::Attribute::Account)
            && *account != crate::http::CredentialOps(credential).account().to_string()
        {
            return None;
        }
        let source = self.data.sources.get(definition.source).ok()?;
        let declaration = source.flags.get(definition.index)?;
        if declaration.offline != OfflinePolicy::RetainOff {
            return None;
        }
        let mut flags = std::collections::BTreeMap::new();
        for (key, parent, configuration) in &self.data.configurations {
            if parent.parent() == provider {
                flags.insert(key.as_str().to_string(), configuration.clone());
            }
        }
        let document = crate::snapshot::Document {
            schema_version: 2,
            environment: environment.as_str().into(),
            revision: revision.0,
            issued_at: lease.issued_at,
            valid_until: lease.valid_until,
            flags,
        };
        if !document.is_valid(environment.as_str(), now)
            || document.fingerprint() != lease.fingerprint
        {
            return None;
        }
        let configuration = document.flags.get(&declaration.key)?;
        let snapshot = Snapshot {
            environment: environment.as_str().into(),
            revision: revision.0,
            issued_at: lease.issued_at,
            valid_until: lease.valid_until,
            source: Source::Cloud,
        };
        let decision = declaration
            .decide(
                context,
                Some(configuration),
                Some(&snapshot),
                None,
                Retention::absent(),
                now,
            )
            .ok()?;
        if decision.value != Value::Boolean(true) || decision.details.source != Source::Cloud {
            return None;
        }
        Some(ClearApproval {
            provider,
            generation: generation.0,
            credential: proof.source,
            credential_revision: credential_revision.0,
            declaration: definition.source,
            index: definition.index,
            scope: definition.scope,
            context: context.clone(),
            binding: binding.clone(),
            document,
            flag: declaration.key.clone(),
        })
    }
}

pub(super) type ClearRecords<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Name,
        &'static Environment,
        &'static Installation,
        &'static Revision,
        &'static DurableRevision,
        &'static ChildOf,
    ),
    (With<Retained>, Without<Provider>),
>;

type CancelableClears<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static Clear, Has<Plan>),
    (Without<Abandoned>, Without<ClearCommitted>),
>;

type PendingClears<'w, 's> =
    Query<'w, 's, (Entity, &'static ChildOf, &'static Clear), (Without<Plan>, Without<Abandoned>)>;

fn propose_clear(
    evaluations: Query<Entity, With<Definition>>,
    authority: ClearAuthority,
    records: ClearRecords,
    pending: Query<&Clear>,
    stores: Query<(), (With<Ready>, Without<StoreFailure>)>,
    now: Res<Now>,
    mut commands: Commands,
) {
    for evaluation in &evaluations {
        let Some(approval) = authority.approval(evaluation, now.0) else {
            continue;
        };
        if !stores.contains(approval.binding.store) {
            continue;
        }
        for (record, key, environment, installation, revision, durable, owner) in &records {
            if owner.parent() != approval.binding.store
                || key.as_str() != approval.flag
                || environment.0 != approval.document.environment
                || installation.0 != approval.binding.installation
                || revision.0 == 0
                || durable.0 != revision.0
                || approval.document.revision <= revision.0
                || pending.iter().any(|clear| clear.record == record)
            {
                continue;
            }
            commands.spawn((
                OperationBundle::named("flags.cache.clear"),
                ChildOf(approval.binding.store),
                Clear {
                    evaluation,
                    record,
                    retained_revision: revision.0,
                    approval,
                    permit: Arc::new(AtomicBool::new(true)),
                },
            ));
            break;
        }
    }
}

fn invalidate_clear(
    operations: CancelableClears,
    authority: ClearAuthority,
    records: Query<(&Revision, &DurableRevision), With<Retained>>,
    now: Res<Now>,
    mut commands: Commands,
) {
    for (entity, clear, planned) in &operations {
        let valid = records.get(clear.record).is_ok_and(|(revision, durable)| {
            revision.0 == clear.retained_revision && durable.0 == clear.retained_revision
        }) && authority
            .approval(clear.evaluation, now.0)
            .is_some_and(|current| current == clear.approval);
        if !valid {
            clear.permit.store(false, Ordering::Release);
            if planned {
                commands.entity(entity).insert(Abandoned);
            } else {
                commands.entity(entity).despawn();
            }
        }
    }
}

fn prepare_clear(
    operations: PendingClears,
    stores: WritableStores,
    stored: Stored,
    mut commands: Commands,
) {
    for (entity, owner, clear) in &operations {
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
        envelope.clear = Some(ClearJournal {
            operation: Uuid::nil(),
            previous: OffRecord {
                environment: clear.approval.document.environment.clone(),
                installation: clear.approval.binding.installation.clone(),
                flag: clear.approval.flag.clone(),
                revision: clear.retained_revision,
            },
            revision: clear.approval.document.revision,
            admitted: false,
        });
        envelope.snapshots.retain(|snapshot| {
            snapshot.identity != clear.approval.binding.identity
                || snapshot.document.environment != clear.approval.document.environment
        });
        envelope.snapshots.push(SavedSnapshot {
            identity: clear.approval.binding.identity.clone(),
            document: clear.approval.document.clone(),
        });
        match Plan::capture(envelope) {
            Ok(plan) => {
                commands.entity(entity).insert(plan);
                commands.entity(store).insert(Writing(entity));
                break;
            }
            Err(error) => {
                commands.entity(store).insert(StoreFailure(error));
            }
        }
    }
}
