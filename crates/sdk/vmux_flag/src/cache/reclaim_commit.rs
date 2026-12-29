use std::time::{SystemTime, UNIX_EPOCH};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, Revision};

use super::reclaim::{
    Clear, ClearApproval, ClearCommitted, ClearConfiguration, ClearLookup, ClearProvider,
};
use super::{
    Abandoned, Artifact, Disable, DurableRevision, LastOperation, Phase, Plan, Retained,
    RetentionCleared, StagePhase, Store, StoreFailure, Writing,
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

fn admit_clear(
    proposals: Query<
        (Entity, &ChildOf, &Plan, &Phase, &Clear, Has<Abandoned>),
        Without<ClearCommitted>,
    >,
    stores: Query<&Writing, (With<Store>, Without<StoreFailure>)>,
    records: Query<(&Revision, &DurableRevision), (With<Retained>, Without<Provider>)>,
    providers: Query<ClearProvider, With<Provider>>,
    lookup: Query<ClearLookup>,
    configurations: Query<ClearConfiguration>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for (entity, parent, proposal, phase, clear, abandoned) in &proposals {
        let store = parent.parent();
        if *phase != Phase::Accepted
            || proposal.envelope.sequence != proposal.sequence
            || proposal.envelope.operation != Some(proposal.operation)
            || !stores.get(store).is_ok_and(|writing| writing.0 == entity)
        {
            continue;
        }
        let fresh = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(now, |time| time.as_secs().max(now));
        let is_current = records.get(clear.record).is_ok_and(|(current, durable)| {
            current.0 == clear.retained_revision && durable.0 == clear.retained_revision
        });
        if abandoned
            || !is_current
            || !ClearApproval::try_from((
                clear.evaluation,
                fresh,
                &providers,
                &lookup,
                &configurations,
            ))
            .is_ok_and(|current| current == clear.approval)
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
        let mut envelope = proposal.envelope.clone();
        envelope.retained.retain(|record| {
            record.environment != clear.approval.document.environment
                || record.installation != clear.approval.installation
                || record.flag != clear.approval.flag
        });
        let final_plan = match envelope.clear.as_mut() {
            Some(journal) => {
                journal.admitted = true;
                Plan::capture(envelope)
            }
            None => Err("clear proposal has no journal".into()),
        };
        let final_plan = match final_plan {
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
    stores: Query<&Writing, (With<Store>, Without<StoreFailure>)>,
    records: Query<(&Revision, &DurableRevision), (With<Retained>, Without<Provider>)>,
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
            || !stores.get(store).is_ok_and(|writing| writing.0 == entity)
        {
            continue;
        }
        let is_current = records.get(clear.record).is_ok_and(|(current, durable)| {
            current.0 == clear.retained_revision && durable.0 == clear.retained_revision
        });
        let valid = !abandoned && committed_clears.contains(entity) && is_current;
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
            let revision = match records.get(clear.record) {
                Ok((revision, _)) => revision.0.max(clear.retained_revision),
                Err(_) => clear.retained_revision,
            };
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
