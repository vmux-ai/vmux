use std::sync::Arc;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use uuid::Uuid;
use vmux_ecs::{OperationBundle, Revision};

use super::{
    Accepted, ApplyPhase, Artifact, Binding, LastOperation, Phase, Plan, Ready, Save, SaveSnapshot,
    StagePhase, Store, StoreFailure, StoreRecord, StoreRecordFilter, Writing,
};
use crate::cache_document::{Envelope, SavedSnapshot};
use crate::flag::Source;
use crate::runtime::{Lease, Now};
use crate::snapshot::ValidDocument;
use crate::{Generation, Provider};

pub(super) struct SnapshotsPlugin;

impl bevy_app::Plugin for SnapshotsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, observe.in_set(StagePhase::Observe))
            .add_systems(Update, receive.in_set(StagePhase::ReceiveSnapshot))
            .add_systems(Update, prepare.in_set(StagePhase::PrepareSnapshot))
            .add_systems(Update, apply.in_set(ApplyPhase::Snapshot));
    }
}

fn observe(
    mut input: MessageReader<crate::SnapshotAccepted>,
    providers: Query<(&Revision, &Generation, &Lease, &Binding), With<Provider>>,
    mut requests: MessageWriter<SaveSnapshot>,
) {
    for received in input.read() {
        if received.source != Source::Cloud {
            continue;
        }
        let Ok((revision, generation, lease, binding)) = providers.get(received.provider) else {
            continue;
        };
        if generation.0 != received.generation
            || revision.0 != received.document.revision
            || !lease.available
            || lease.fingerprint != <[u8; 32]>::from(&received.document)
        {
            continue;
        }
        requests.write(SaveSnapshot {
            store: binding.store,
            identity: binding.identity.clone(),
            document: received.document.clone(),
        });
    }
}

fn receive(
    mut requests: MessageReader<SaveSnapshot>,
    stores: Query<Has<StoreFailure>, With<Store>>,
    existing: Query<(Entity, &ChildOf, &Save), Without<Plan>>,
    now: Query<&Now>,
    mut commands: Commands,
) {
    let now = now.single().map_or(0, |now| now.0);
    for request in requests.read() {
        if !stores.get(request.store).is_ok_and(|failed| !failed)
            || request.identity.is_empty()
            || ValidDocument::try_from((
                &request.document,
                request.document.environment.as_str(),
                now,
            ))
            .is_err()
        {
            continue;
        }
        let mut pending = None;
        for (entity, owner, save) in &existing {
            if owner.parent() == request.store
                && save.identity == request.identity
                && save.document.environment == request.document.environment
            {
                pending = Some((entity, save));
                break;
            }
        }
        if let Some((entity, save)) = pending {
            if request.document.revision < save.document.revision
                || request.document.revision == save.document.revision
                    && (<[u8; 32]>::from(&request.document) != <[u8; 32]>::from(&save.document)
                        || request.document.issued_at < save.document.issued_at)
            {
                continue;
            }
            commands.entity(entity).insert(Save {
                identity: request.identity.clone(),
                document: request.document.clone(),
            });
            continue;
        }
        commands.spawn((
            OperationBundle::named("flags.cache.snapshot"),
            ChildOf(request.store),
            Save {
                identity: request.identity.clone(),
                document: request.document.clone(),
            },
        ));
    }
}

fn prepare(
    operations: Query<(Entity, &ChildOf, &Save), Without<Plan>>,
    stores: Query<
        (Has<Store>, Option<(&Revision, &LastOperation)>),
        (With<Ready>, Without<Writing>, Without<StoreFailure>),
    >,
    records: Query<StoreRecord, StoreRecordFilter>,
    mut commands: Commands,
) {
    for (entity, owner, save) in &operations {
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
        if envelope.snapshots.iter().any(|snapshot| {
            snapshot.identity == save.identity
                && snapshot.document.environment == save.document.environment
                && (snapshot.document.revision > save.document.revision
                    || snapshot.document.revision == save.document.revision
                        && (<[u8; 32]>::from(&snapshot.document)
                            != <[u8; 32]>::from(&save.document)
                            || snapshot.document.issued_at > save.document.issued_at))
        }) {
            commands.entity(entity).despawn();
            continue;
        }
        let Some(sequence) = envelope.sequence.checked_add(1) else {
            commands
                .entity(store)
                .insert(StoreFailure("cache sequence is exhausted".into()));
            continue;
        };
        let operation = Uuid::new_v4();
        envelope.sequence = sequence;
        envelope.operation = Some(operation);
        envelope.snapshots.retain(|snapshot| {
            snapshot.identity != save.identity
                || snapshot.document.environment != save.document.environment
        });
        envelope.snapshots.push(SavedSnapshot {
            identity: save.identity.clone(),
            document: save.document.clone(),
        });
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

fn apply(
    operations: Query<(Entity, &ChildOf, &Plan, &Phase, &Save)>,
    stores: Query<&Writing, With<Store>>,
    artifacts: Query<(Entity, &Name, &ChildOf, &Artifact)>,
    mut accepted: MessageWriter<Accepted>,
    mut commands: Commands,
) {
    for (entity, owner, plan, phase, save) in &operations {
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
        let bytes = serde_json::to_vec(&save.document).expect("accepted snapshot artifact");
        let mut found = false;
        for (snapshot, environment, parent, artifact) in &artifacts {
            if parent.parent() == store
                && environment.as_str() == save.document.environment
                && artifact.identity == save.identity
            {
                commands.entity(snapshot).insert(Artifact {
                    identity: save.identity.clone(),
                    bytes: bytes.clone(),
                });
                found = true;
                break;
            }
        }
        if !found {
            commands.spawn((
                Name::new(save.document.environment.clone()),
                ChildOf(store),
                Artifact {
                    identity: save.identity.clone(),
                    bytes,
                },
            ));
        }
        commands
            .entity(store)
            .insert((Revision(plan.sequence), LastOperation(Some(plan.operation))))
            .remove::<Writing>();
        accepted.write(Accepted {
            store,
            operation: plan.operation,
            sequence: plan.sequence,
        });
        commands.entity(entity).despawn();
    }
}
