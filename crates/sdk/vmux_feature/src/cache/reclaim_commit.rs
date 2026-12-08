use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{OperationBundle, Revision};
use vmux_job::Job;

use super::reclaim::{Clear, ClearAuthority, ClearCommitted, ClearRecords};
use super::{
    Abandoned, Artifact, Disable, Handle, LastOperation, Phase, Plan, RetentionCleared, RetryAt,
    StagePhase, Store, StoreFailure, WriteFailure, Writing,
};
use crate::cache_document::OffRecord;
use crate::driver::cache::{Cleanup, Stage, Write};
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

type CompletedClears<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Plan,
        &'static Phase,
        &'static Clear,
        Has<Abandoned>,
    ),
    With<ClearCommitted>,
>;

type ClearProposals<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Plan,
        &'static Phase,
        &'static Clear,
        Has<Abandoned>,
    ),
    Without<ClearCommitted>,
>;

#[derive(SystemParam)]
struct ClearCommit<'w, 's> {
    stores: Query<'w, 's, &'static Writing, With<Store>>,
    records: ClearRecords<'w, 's>,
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
                || record.installation != clear.approval.binding.installation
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
    proposals: ClearProposals,
    committed: ClearCommit,
    authority: ClearAuthority,
    handles: Query<&Handle>,
    now: Res<Now>,
    mut commands: Commands,
) {
    for (entity, parent, proposal, phase, clear, abandoned) in &proposals {
        let store = parent.parent();
        if *phase != Phase::Accepted
            || !super::PlanOps(proposal).correlated()
            || !committed.owns(store, entity)
        {
            continue;
        }
        let fresh = crate::runtime::NowOps(&now).fresh();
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
        let Ok(handle) = handles.get(store) else {
            continue;
        };
        let final_plan = match ClearCommit::plan(proposal, clear) {
            Ok(plan) => plan,
            Err(error) => {
                commands.entity(store).insert(StoreFailure(error));
                continue;
            }
        };
        let result = Write {
            writer: handle.0.clone(),
            operation: final_plan.operation,
            bytes: final_plan.bytes.clone(),
            permit: None,
            #[cfg(test)]
            fail_directory_sync: false,
            #[cfg(test)]
            fail_before_replacement: false,
        }
        .run();
        match result.stage {
            Stage::Durable => {
                commands
                    .entity(entity)
                    .insert((final_plan, Phase::Accepted, ClearCommitted));
            }
            Stage::Replaced => {
                commands.entity(entity).insert((
                    final_plan,
                    Phase::Confirm,
                    ClearCommitted,
                    WriteFailure(
                        result
                            .error
                            .unwrap_or_else(|| "clear durability is uncertain".into()),
                    ),
                ));
            }
            Stage::NotInstalled => {
                if result.temporary.is_some()
                    && let Err(error) = (Cleanup {
                        writer: handle.0.clone(),
                        operation: final_plan.operation,
                    })
                    .run()
                {
                    commands.entity(store).insert(StoreFailure(error));
                    continue;
                }
                commands.entity(entity).insert((
                    Phase::Write,
                    RetryAt(fresh.saturating_add(1)),
                    WriteFailure(
                        result
                            .error
                            .unwrap_or_else(|| "clear commit was not installed".into()),
                    ),
                ));
            }
        }
    }
}

fn apply_clear(
    operations: CompletedClears,
    committed: ClearCommit,
    committed_clears: Query<(), With<ClearCommitted>>,
    artifacts: Query<(Entity, &Name, &ChildOf, &Artifact)>,
    mut accepted: MessageWriter<RetentionCleared>,
    mut commands: Commands,
) {
    for (entity, owner, plan, phase, clear, abandoned) in &operations {
        let store = owner.parent();
        if *phase != Phase::Accepted
            || !super::PlanOps(plan).correlated()
            || !committed.owns(store, entity)
        {
            continue;
        }
        let valid = !abandoned
            && committed_clears.contains(entity)
            && committed.current(clear.record, clear.retained_revision);
        if valid {
            let document = &clear.approval.document;
            let identity = &clear.approval.binding.identity;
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
                .insert(Retention::absent());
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
                        installation: clear.approval.binding.installation.clone(),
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
