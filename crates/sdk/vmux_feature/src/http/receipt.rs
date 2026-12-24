use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::Revision;
use vmux_job::{BlockingTaskFailed, JobSet};

use super::{
    Authentication, Candidate, Credentials, Endpoint, FetchOutcome, Pending, PollDelay, PollState,
    SubmittedOwner,
};
use crate::flag::Source;
use crate::runtime::{Lease, Now};
use crate::{Generation, Provider, Receive, RefreshFailed, Set, snapshot::Document};

pub(super) struct ReceiptPlugin;

impl bevy_app::Plugin for ReceiptPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, receive.after(JobSet::Apply).before(Set::Accept))
            .add_systems(Update, validate.after(Set::Evaluate));
    }
}

type FetchResults<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static ChildOf,
        &'static Pending,
        &'static SubmittedOwner,
        Option<&'static mut FetchOutcome>,
        Option<&'static BlockingTaskFailed<FetchOutcome>>,
    ),
    Or<(With<FetchOutcome>, With<BlockingTaskFailed<FetchOutcome>>)>,
>;

type ReceivingProviders<'w, 's> = Query<
    'w,
    's,
    (&'static Generation, &'static Lease, &'static mut PollState),
    (With<Provider>, With<Endpoint>),
>;

#[derive(bevy_ecs::system::SystemParam)]
struct ReceiptContext<'w, 's> {
    credentials: Credentials<'w, 's>,
    now: Res<'w, Now>,
    contexts: Query<'w, 's, &'static crate::flag::Context>,
}

impl ReceiptContext<'_, '_> {
    fn has_current_contexts(&self, pending: &Pending) -> bool {
        for (scope, captured) in &pending.contexts {
            if !self
                .contexts
                .get(*scope)
                .is_ok_and(|context| context == captured)
            {
                return false;
            }
        }
        true
    }
}

fn receive(
    mut results: FetchResults,
    mut providers: ReceivingProviders,
    authority: ReceiptContext,
    mut accepted: MessageWriter<Receive>,
    mut failures: MessageWriter<RefreshFailed>,
    mut commands: Commands,
) {
    for (entity, owner, pending, submitted, outcome, failed) in &mut results {
        let provider = owner.parent();
        let Ok((generation, lease, mut state)) = providers.get_mut(provider) else {
            commands.entity(entity).despawn();
            continue;
        };
        if submitted.0 != Some(owner.parent())
            || generation.0 != pending.generation
            || state.pending != Some(entity)
            || state.credential != pending.credential
            || !authority.has_current_contexts(pending)
            || pending.credential.is_some_and(|(source, revision)| {
                !authority
                    .credentials
                    .get(source)
                    .is_ok_and(|(credential, current)| {
                        current.0 == revision && credential.as_ref().expires_at > authority.now.0
                    })
            })
        {
            if state.pending == Some(entity) {
                state.pending = None;
                state.etag = None;
                state.next_at = authority.now.0;
                commands.entity(provider).remove::<Authentication>();
            }
            commands.entity(entity).despawn();
            continue;
        }
        let (entropy, outcome) = match (outcome, failed) {
            (Some(mut outcome), _) => (
                outcome.entropy,
                outcome
                    .result
                    .take()
                    .unwrap_or_else(|| Err("consumed feature fetch".into())),
            ),
            (None, Some(failed)) => (0, Err(failed.error.to_string())),
            (None, None) => (0, Err("consumed feature fetch".into())),
        };
        let mut success = false;
        if let Ok(response) = outcome {
            if response.status == 304 && pending.conditional && lease.available {
                success = true;
            } else if response.status == 200
                && let Ok(document) = Document::try_from(response.bytes.as_slice())
            {
                commands.entity(provider).insert(Candidate {
                    receipt: entity,
                    environment: document.environment.clone(),
                    generation: generation.0,
                    revision: document.revision,
                    issued_at: document.issued_at,
                    valid_until: document.valid_until,
                    fingerprint: document.fingerprint(),
                    etag: response.etag,
                    entropy,
                    credential: pending.credential,
                    contexts: pending.contexts.clone(),
                });
                accepted.write(Receive {
                    receipt: Some(entity),
                    provider,
                    generation: generation.0,
                    document,
                    source: Source::Cloud,
                });
                success = true;
            }
        }
        state.pending = None;
        if success {
            state.failures = 0;
        } else {
            state.failures = state.failures.saturating_add(1);
            state.etag = None;
            commands.entity(provider).remove::<Authentication>();
            failures.write(RefreshFailed {
                provider,
                generation: generation.0,
            });
        }
        state.next_at = authority
            .now
            .0
            .saturating_add(PollDelay::from((state.as_ref(), entropy)).0);
        commands.entity(entity).despawn();
    }
}

fn validate(
    mut receipts: MessageReader<crate::SnapshotAccepted>,
    mut providers: Query<(
        Entity,
        &Name,
        &Revision,
        &Generation,
        &Lease,
        &Candidate,
        &mut PollState,
    )>,
    now: Res<Now>,
    mut commands: Commands,
) {
    let mut accepted = std::collections::BTreeMap::new();
    for receipt in receipts.read() {
        accepted.insert(receipt.provider, receipt);
    }
    for (provider, environment, revision, generation, lease, candidate, mut state) in &mut providers
    {
        if lease.available
            && environment.as_str() == candidate.environment
            && accepted.get(&provider).is_some_and(|receipt| {
                receipt.receipt == Some(candidate.receipt)
                    && receipt.generation == candidate.generation
                    && receipt.document.revision == candidate.revision
                    && receipt.document.fingerprint() == candidate.fingerprint
                    && receipt.source == Source::Cloud
            })
            && generation.0 == candidate.generation
            && revision.0 == candidate.revision
            && lease.fingerprint == candidate.fingerprint
            && lease.issued_at == candidate.issued_at
            && lease.valid_until == candidate.valid_until
        {
            state.etag = candidate.etag.clone();
            if let Some((source, source_revision)) = candidate.credential {
                commands.entity(provider).insert(Authentication {
                    source,
                    source_revision,
                    generation: generation.0,
                    revision: candidate.revision,
                    contexts: candidate.contexts.clone(),
                });
            } else {
                commands.entity(provider).remove::<Authentication>();
            }
        } else {
            commands.entity(provider).remove::<Authentication>();
            state.etag = None;
            state.failures = state.failures.saturating_add(1);
            state.next_at = now
                .0
                .saturating_add(PollDelay::from((state.as_ref(), candidate.entropy)).0);
        }
        commands.entity(provider).remove::<Candidate>();
    }
}
