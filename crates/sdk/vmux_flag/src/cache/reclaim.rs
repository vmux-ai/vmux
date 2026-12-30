use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use uuid::Uuid;
use vmux_ecs::{OperationBundle, Revision};

use super::{
    Abandoned, Binding, DurableRevision, Environment, Installation, LastOperation, Plan, Ready,
    Retained, StagePhase, Store, StoreFailure, StoreRecord, StoreRecordFilter, Writing,
};
use crate::cache_document::{ClearJournal, Envelope, OffRecord, SavedSnapshot};
use crate::flag::{
    Attribute, Configuration, Context, Decision, OfflinePolicy, Retention, Snapshot, Source,
    SubjectKind, Value,
};
use crate::http::{Authentication, Credential, CredentialSource};
use crate::runtime::{Lease, Now};
use crate::snapshot::{Document, ValidDocument};
use crate::{Definition, FlagDeclarations, Generation, Provider};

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
    pub(super) store: Entity,
    pub(super) identity: String,
    pub(super) installation: String,
    pub(super) document: Document,
    pub(super) flag: String,
}

#[derive(Component)]
pub(super) struct ClearCommitted;

#[derive(QueryData)]
pub(super) struct ClearProvider {
    environment: &'static Name,
    revision: &'static Revision,
    generation: &'static Generation,
    lease: &'static Lease,
    binding: &'static Binding,
    source: &'static CredentialSource,
    proof: &'static Authentication,
}

#[derive(QueryData)]
pub(super) struct ClearLookup {
    definition: Option<(&'static Definition, &'static ChildOf)>,
    credential: Option<(&'static Credential, &'static Revision)>,
    declarations: Option<&'static FlagDeclarations>,
    context: Option<&'static Context>,
    ready: Has<Ready>,
    store_failed: Has<StoreFailure>,
}

#[derive(QueryData)]
pub(super) struct ClearConfiguration {
    key: &'static Name,
    parent: &'static ChildOf,
    configuration: &'static Configuration,
}

impl<'w, 's>
    From<(
        Entity,
        &str,
        u64,
        &Lease,
        &Query<'w, 's, ClearConfiguration>,
    )> for Document
{
    fn from(
        (provider, environment, revision, lease, configurations): (
            Entity,
            &str,
            u64,
            &Lease,
            &Query<'w, 's, ClearConfiguration>,
        ),
    ) -> Self {
        let flags = configurations
            .iter()
            .filter(|r| r.parent.parent() == provider)
            .map(|r| (r.key.as_str().to_string(), r.configuration.clone()))
            .collect();
        Self {
            schema_version: 2,
            environment: environment.into(),
            revision,
            issued_at: lease.issued_at,
            valid_until: lease.valid_until,
            flags,
        }
    }
}

impl<'w1, 's1, 'w2, 's2, 'w3, 's3>
    TryFrom<(
        Entity,
        u64,
        &Query<'w1, 's1, ClearProvider, With<Provider>>,
        &Query<'w2, 's2, ClearLookup>,
        &Query<'w3, 's3, ClearConfiguration>,
    )> for ClearApproval
{
    type Error = ();

    fn try_from(
        (evaluation, now, providers, lookup, configurations): (
            Entity,
            u64,
            &Query<'w1, 's1, ClearProvider, With<Provider>>,
            &Query<'w2, 's2, ClearLookup>,
            &Query<'w3, 's3, ClearConfiguration>,
        ),
    ) -> Result<Self, Self::Error> {
        let (def, owner) = lookup
            .get(evaluation)
            .map_err(|_| ())?
            .definition
            .ok_or(())?;
        let provider = owner.parent();
        let p = providers.get(provider).map_err(|_| ())?;
        let (cred, cred_rev) = lookup
            .get(p.source.0)
            .map_err(|_| ())?
            .credential
            .ok_or(())?;
        let ctx = lookup.get(def.scope).map_err(|_| ())?.context.ok_or(())?;
        let (env, rev, generation, lease) = (
            p.environment.as_str(),
            p.revision.0,
            p.generation.0,
            p.lease,
        );
        let proof_ok = (
            p.proof.source,
            p.proof.source_revision,
            p.proof.generation,
            p.proof.revision,
        ) == (p.source.0, cred_rev.0, generation, rev)
            && p.proof
                .contexts
                .iter()
                .any(|(s, c)| *s == def.scope && c == ctx);
        let account_ok = !matches!(ctx.attributes.get(&Attribute::Account), Some(Value::String(a)) if *a != cred.as_ref().account_id.to_string());
        if !(lease.available
            && lease.source == Source::Cloud
            && lease.generation == generation
            && now < lease.valid_until
            && cred.as_ref().expires_at > now
            && cred.as_ref().environment == env
            && proof_ok
            && ctx.subject.kind == SubjectKind::Installation
            && ctx.subject.key == p.binding.installation
            && account_ok)
        {
            return Err(());
        }
        let decl = lookup
            .get(def.source)
            .map_err(|_| ())?
            .declarations
            .and_then(|s| s.0.get(def.index))
            .filter(|d| d.offline == OfflinePolicy::RetainOff)
            .ok_or(())?;
        let document = Document::from((provider, env, rev, lease, configurations));
        let config = (ValidDocument::try_from((&document, env, now)).is_ok()
            && <[u8; 32]>::from(&document) == lease.fingerprint)
            .then(|| document.flags.get(&decl.key))
            .flatten()
            .ok_or(())?;
        let snap = Snapshot {
            environment: env.into(),
            revision: rev,
            issued_at: lease.issued_at,
            valid_until: lease.valid_until,
            source: Source::Cloud,
        };
        let decision = Decision::try_from((
            decl,
            ctx,
            Some(config),
            Some(&snap),
            None,
            Retention::ABSENT,
            now,
        ))
        .map_err(|_| ())?;
        if decision.value != Value::Boolean(true) || decision.details.source != Source::Cloud {
            return Err(());
        }
        Ok(Self {
            provider,
            generation,
            credential: p.proof.source,
            credential_revision: cred_rev.0,
            declaration: def.source,
            index: def.index,
            scope: def.scope,
            context: ctx.clone(),
            store: p.binding.store,
            identity: p.binding.identity.clone(),
            installation: p.binding.installation.clone(),
            document,
            flag: decl.key.clone(),
        })
    }
}

fn propose_clear(
    evaluations: Query<Entity, With<Definition>>,
    providers: Query<ClearProvider, With<Provider>>,
    lookup: Query<ClearLookup>,
    configurations: Query<ClearConfiguration>,
    records: Query<
        (
            Entity,
            &Name,
            &Environment,
            &Installation,
            &Revision,
            &DurableRevision,
            &ChildOf,
        ),
        (With<Retained>, Without<Provider>),
    >,
    pending: Query<&Clear>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for evaluation in &evaluations {
        let Ok(approval) =
            ClearApproval::try_from((evaluation, now, &providers, &lookup, &configurations))
        else {
            continue;
        };
        if !lookup
            .get(approval.store)
            .is_ok_and(|store| store.ready && !store.store_failed)
        {
            continue;
        }
        for (record, key, environment, installation, revision, durable, owner) in &records {
            if owner.parent() != approval.store
                || key.as_str() != approval.flag
                || environment.0 != approval.document.environment
                || installation.0 != approval.installation
                || revision.0 == 0
                || durable.0 != revision.0
                || approval.document.revision <= revision.0
                || pending.iter().any(|clear| clear.record == record)
            {
                continue;
            }
            commands.spawn((
                OperationBundle::named("flags.cache.clear"),
                ChildOf(approval.store),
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
    operations: Query<(Entity, &Clear, Has<Plan>), (Without<Abandoned>, Without<ClearCommitted>)>,
    providers: Query<ClearProvider, With<Provider>>,
    lookup: Query<ClearLookup>,
    configurations: Query<ClearConfiguration>,
    records: Query<(&Revision, &DurableRevision), With<Retained>>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (entity, clear, planned) in &operations {
        let valid = records.get(clear.record).is_ok_and(|(revision, durable)| {
            revision.0 == clear.retained_revision && durable.0 == clear.retained_revision
        }) && ClearApproval::try_from((
            clear.evaluation,
            now,
            &providers,
            &lookup,
            &configurations,
        ))
        .is_ok_and(|current| current == clear.approval);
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
    operations: Query<(Entity, &ChildOf, &Clear), (Without<Plan>, Without<Abandoned>)>,
    stores: Query<
        (Has<Store>, Option<(&Revision, &LastOperation)>),
        (With<Ready>, Without<Writing>, Without<StoreFailure>),
    >,
    records: Query<StoreRecord, StoreRecordFilter>,
    mut commands: Commands,
) {
    for (entity, owner, clear) in &operations {
        let store = owner.parent();
        let Ok((is_store, header)) = stores.get(store) else {
            continue;
        };
        let envelope = match (is_store, header) {
            (true, Some((sequence, operation))) => {
                Envelope::try_from((store, sequence, operation, &records))
            }
            _ => Err("cache Store is missing".into()),
        };
        let mut envelope = match envelope {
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
                installation: clear.approval.installation.clone(),
                flag: clear.approval.flag.clone(),
                revision: clear.retained_revision,
            },
            revision: clear.approval.document.revision,
            admitted: false,
        });
        envelope.snapshots.retain(|snapshot| {
            snapshot.identity != clear.approval.identity
                || snapshot.document.environment != clear.approval.document.environment
        });
        envelope.snapshots.push(SavedSnapshot {
            identity: clear.approval.identity.clone(),
            document: clear.approval.document.clone(),
        });
        match Plan::try_from(envelope) {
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
