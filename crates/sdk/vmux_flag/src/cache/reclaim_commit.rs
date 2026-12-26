use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{OperationBundle, Revision};

use super::reclaim::{Clear, ClearAuthority, ClearCommitted};
use super::{
    Abandoned, Artifact, Disable, DurableRevision, Environment, Installation, LastOperation, Phase,
    Plan, Retained, RetentionCleared, StagePhase, Store, StoreFailure, Writing,
};
use crate::Provider;
use crate::cache_document::OffRecord;
use crate::flag::Retention;
use crate::runtime::Now;

pub(super) struct ReclaimCommitPlugin;

impl bevy_app::Plugin for ReclaimCommitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (admit_clear, apply_clear)
                .chain()
                .in_set(StagePhase::ClearCommit),
        );
    }
}

#[derive(SystemParam)]
struct ClearCommit<'w, 's> {
    stores: Query<'w, 's, &'static Writing, (With<Store>, Without<StoreFailure>)>,
    records: Query<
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
    >,
}

impl ClearCommit<'_, '_> {
    fn owns(&self, store: Entity, operation: Entity) -> bool {
        self.stores
            .get(store)
            .is_ok_and(|writing| writing.0 == operation)
    }

    fn current(&self, record: Entity, revision: u64) -> bool {
        self.records
            .get(record)
            .is_ok_and(|(_, _, _, _, current, durable, _)| {
                current.0 == revision && durable.0 == revision
            })
    }

    fn revision(&self, record: Entity, minimum: u64) -> u64 {
        match self.records.get(record) {
            Ok((_, _, _, _, revision, _, _)) => revision.0.max(minimum),
            Err(_) => minimum,
        }
    }

    fn plan(proposal: &Plan, clear: &Clear) -> Result<Plan, String> {
        let mut envelope = proposal.envelope.clone();
        envelope.retained.retain(|record| {
            record.environment != clear.approval.document.environment
                || record.installation != clear.approval.installation
                || record.flag != clear.approval.flag
        });
        let Some(journal) = &mut envelope.clear else {
            return Err("clear proposal has no journal".into());
        };
        journal.admitted = true;
        Plan::capture(envelope)
    }
}

fn admit_clear(
    proposals: Query<
        (Entity, &ChildOf, &Plan, &Phase, &Clear, Has<Abandoned>),
        Without<ClearCommitted>,
    >,
    committed: ClearCommit,
    authority: ClearAuthority,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (entity, parent, proposal, phase, clear, abandoned) in &proposals {
        let store = parent.parent();
        if *phase != Phase::Accepted
            || proposal.envelope.sequence != proposal.sequence
            || proposal.envelope.operation != Some(proposal.operation)
            || !committed.owns(store, entity)
        {
            continue;
        }
        let fresh = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(now, |time| time.as_secs().max(now));
        if abandoned
            || !committed.current(clear.record, clear.retained_revision)
            || authority
                .approval(clear.evaluation, fresh)
                .is_none_or(|current| current != clear.approval)
        {
            commands
                .entity(store)
                .insert((
                    Revision(proposal.sequence),
                    LastOperation(Some(proposal.operation)),
                ))
                .remove::<Writing>();
            commands.entity(entity).despawn();
            continue;
        }
        let final_plan = match ClearCommit::plan(proposal, clear) {
            Ok(plan) => plan,
            Err(error) => {
                commands
                    .entity(store)
                    .insert(StoreFailure(error))
                    .remove::<Writing>();
                commands.entity(entity).despawn();
                continue;
            }
        };
        commands
            .entity(entity)
            .insert((final_plan, Phase::Write, ClearCommitted));
    }
}

fn apply_clear(
    operations: Query<
        (Entity, &ChildOf, &Plan, &Phase, &Clear, Has<Abandoned>),
        With<ClearCommitted>,
    >,
    committed: ClearCommit,
    committed_clears: Query<(), With<ClearCommitted>>,
    artifacts: Query<(Entity, &Name, &ChildOf, &Artifact)>,
    mut accepted: MessageWriter<RetentionCleared>,
    mut commands: Commands,
) {
    for (entity, owner, plan, phase, clear, abandoned) in &operations {
        let store = owner.parent();
        if *phase != Phase::Accepted
            || plan.envelope.sequence != plan.sequence
            || plan.envelope.operation != Some(plan.operation)
            || !committed.owns(store, entity)
        {
            continue;
        }
        let valid = !abandoned
            && committed_clears.contains(entity)
            && committed.current(clear.record, clear.retained_revision);
        if valid {
            let document = &clear.approval.document;
            let identity = &clear.approval.identity;
            let bytes = serde_json::to_vec(document).expect("accepted clear snapshot");
            let mut found = false;
            for (entity, environment, owner, artifact) in &artifacts {
                if owner.parent() == store
                    && environment.as_str() == document.environment
                    && artifact.identity == *identity
                {
                    commands.entity(entity).insert(Artifact {
                        identity: identity.clone(),
                        bytes: bytes.clone(),
                    });
                    found = true;
                    break;
                }
            }
            if !found {
                commands.spawn((
                    Name::new(document.environment.clone()),
                    ChildOf(store),
                    Artifact {
                        identity: identity.clone(),
                        bytes,
                    },
                ));
            }
            commands.entity(clear.record).despawn();
            commands
                .entity(clear.evaluation)
                .try_insert(Retention::absent());
            accepted.write(RetentionCleared {
                evaluation: clear.evaluation,
                operation: plan
                    .envelope
                    .clear
                    .as_ref()
                    .map_or(plan.operation, |journal| journal.operation),
                revision: clear.approval.document.revision,
            });
        } else {
            let revision = committed.revision(clear.record, clear.retained_revision);
            commands.spawn((
                OperationBundle::named("flags.cache.disable"),
                ChildOf(store),
                Disable {
                    evaluation: clear.evaluation,
                    record: OffRecord {
                        environment: clear.approval.document.environment.clone(),
                        installation: clear.approval.installation.clone(),
                        flag: clear.approval.flag.clone(),
                        revision,
                    },
                },
            ));
        }
        commands
            .entity(store)
            .insert((Revision(plan.sequence), LastOperation(Some(plan.operation))))
            .remove::<Writing>();
        commands.entity(entity).despawn();
    }
}
