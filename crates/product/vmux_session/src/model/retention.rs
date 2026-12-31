use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_api::session::SessionId;
pub use vmux_contract::session::ProviderSessionTombstones;
use vmux_ecs::{ArchivedAt, ExternalIdentityIndex};

use super::{
    ArchiveRequest, Cleanup, CleanupRequest, ProviderArchive, ProviderArchiveCompleted,
    ProviderArchiveRequest, ProviderArchiveWriteRequest, ProviderKind, ProviderSessionId,
    ProviderSessionKey, ProviderSessionRestoreRequest, ProviderSessionTombstone, RetentionSet,
    Session, SourceUpdatedAt,
};

pub(super) struct RetentionPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RetentionStep {
    Archive,
    Reclaim,
}

impl Plugin for RetentionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ArchiveSequence>()
            .add_message::<ArchiveRequest>()
            .add_message::<ProviderArchiveRequest>()
            .add_message::<ProviderArchiveWriteRequest>()
            .add_message::<ProviderArchiveCompleted>()
            .add_message::<ProviderSessionRestoreRequest>()
            .add_message::<CleanupRequest>()
            .configure_sets(
                Update,
                (RetentionStep::Archive, RetentionStep::Reclaim)
                    .chain()
                    .in_set(RetentionSet),
            )
            .add_systems(
                Update,
                (
                    (archive, archive_provider, finish_provider_archives)
                        .chain()
                        .in_set(RetentionStep::Archive),
                    (restore_tombstones, cleanup)
                        .chain()
                        .in_set(RetentionStep::Reclaim),
                ),
            );
    }
}

#[derive(Resource, Default)]
struct ArchiveSequence(u64);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct ArchiveWritePending {
    pub(crate) revision: u64,
    in_flight: u64,
}

fn archive(
    mut requests: PopulatedMessageReader<ArchiveRequest>,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    for request in requests.read() {
        mutations.write(crate::mutation::Request::from((
            request.id.clone(),
            crate::mutation::Mutation {
                archived_at: request.archived_at,
                ..crate::mutation::Mutation::from(crate::mutation::MutationKind::Archive)
            },
        )));
    }
}

fn archive_provider(
    mut requests: PopulatedMessageReader<ProviderArchiveRequest>,
    mut sequence: ResMut<ArchiveSequence>,
    index: Res<ExternalIdentityIndex<ProviderKind, ProviderSessionId, ProviderArchive>>,
    mut overrides: Query<
        (
            Entity,
            &mut SourceUpdatedAt,
            Option<&ArchivedAt>,
            Option<&mut ArchiveWritePending>,
        ),
        With<ProviderArchive>,
    >,
    mut writes: MessageWriter<ProviderArchiveWriteRequest>,
    mut commands: Commands,
) {
    let mut latest = HashMap::<ProviderSessionKey, ProviderArchiveRequest>::new();
    for request in requests.read().cloned() {
        latest.insert(
            ProviderSessionKey::from((&request.kind, &request.id)),
            request,
        );
    }
    for request in latest.into_values() {
        let next_archived_at = request.source_updated_at.max(1);
        let entity = match index.identities.entity(&vmux_ecs::ExternalIdentity {
            provider: request.kind.clone(),
            id: request.id.clone(),
        }) {
            Ok(entity) => entity,
            Err(error) => {
                tracing::warn!("provider archive refused: {error}");
                continue;
            }
        };
        if let Some(entity) = entity {
            let Ok((_, mut source_updated_at, current_archived_at, pending)) =
                overrides.get_mut(entity)
            else {
                continue;
            };
            source_updated_at.0 = request.source_updated_at;
            if request.archived && current_archived_at.is_none() {
                commands.entity(entity).insert(ArchivedAt(next_archived_at));
            } else if !request.archived && current_archived_at.is_some() {
                commands.entity(entity).remove::<ArchivedAt>();
            }
            if request.native {
                sequence.0 = sequence.0.wrapping_add(1).max(1);
                let revision = sequence.0;
                if let Some(mut pending) = pending {
                    pending.revision = revision;
                } else {
                    commands.entity(entity).insert(ArchiveWritePending {
                        revision,
                        in_flight: revision,
                    });
                    writes.write(ProviderArchiveWriteRequest {
                        kind: request.kind.clone(),
                        id: request.id.clone(),
                        archived: request.archived,
                        revision,
                    });
                }
            }
            continue;
        }
        let mut entity = commands.spawn((
            ProviderArchive,
            request.kind.clone(),
            request.id.clone(),
            SourceUpdatedAt(request.source_updated_at),
        ));
        if request.archived {
            entity.insert(ArchivedAt(next_archived_at));
        }
        if request.native {
            sequence.0 = sequence.0.wrapping_add(1).max(1);
            let revision = sequence.0;
            entity.insert(ArchiveWritePending {
                revision,
                in_flight: revision,
            });
            writes.write(ProviderArchiveWriteRequest {
                kind: request.kind.clone(),
                id: request.id.clone(),
                archived: request.archived,
                revision,
            });
        }
    }
}

fn finish_provider_archives(
    mut completed: PopulatedMessageReader<ProviderArchiveCompleted>,
    mut pending: Query<
        (
            Entity,
            &ProviderKind,
            &ProviderSessionId,
            Has<ArchivedAt>,
            &mut ArchiveWritePending,
        ),
        With<ProviderArchive>,
    >,
    mut writes: MessageWriter<ProviderArchiveWriteRequest>,
    mut commands: Commands,
) {
    for result in completed.read() {
        let mut matching = None;
        let mut duplicate = false;
        for (entity, kind, id, _, _) in &pending {
            if kind == &result.kind && id == &result.id && matching.replace(entity).is_some() {
                duplicate = true;
                break;
            }
        }
        if duplicate {
            continue;
        }
        let Some(entity) = matching else {
            continue;
        };
        let Ok((_, kind, id, archived, mut operation)) = pending.get_mut(entity) else {
            continue;
        };
        if operation.in_flight != result.revision {
            continue;
        }
        if operation.revision == result.revision {
            commands.entity(entity).remove::<ArchiveWritePending>();
            continue;
        }
        operation.in_flight = operation.revision;
        writes.write(ProviderArchiveWriteRequest {
            kind: kind.clone(),
            id: id.clone(),
            archived,
            revision: operation.revision,
        });
    }
}

fn restore_tombstones(
    mut requests: PopulatedMessageReader<ProviderSessionRestoreRequest>,
    tombstones: Query<(Entity, &ProviderKind, &ProviderSessionId), With<ProviderSessionTombstone>>,
    mut commands: Commands,
) {
    let mut targets = HashSet::new();
    for request in requests.read() {
        targets.extend(request.keys.iter().cloned());
    }
    if targets.is_empty() {
        return;
    }
    for (entity, kind, id) in &tombstones {
        if targets.contains(&ProviderSessionKey::from((kind, id))) {
            commands.entity(entity).despawn();
        }
    }
}

fn cleanup(
    mut requests: PopulatedMessageReader<CleanupRequest>,
    sessions: Query<
        (
            Entity,
            &SessionId,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        With<Session>,
    >,
    tombstones: Query<(&ProviderKind, &ProviderSessionId), With<ProviderSessionTombstone>>,
    mut commands: Commands,
) {
    let mut requested_sessions = HashSet::new();
    let mut dismissed_providers = HashSet::new();
    for request in requests.read() {
        for id in &request.sessions {
            requested_sessions.insert(id.clone());
        }
        for key in &request.providers {
            dismissed_providers.insert(key.clone());
        }
    }
    if requested_sessions.is_empty() && dismissed_providers.is_empty() {
        return;
    }
    let sessions = sessions
        .iter()
        .map(|(entity, id, kind, provider_id)| {
            (
                entity,
                id.clone(),
                kind.zip(provider_id)
                    .map(|(kind, id)| ProviderSessionKey::from((kind, id))),
            )
        })
        .collect::<Vec<_>>();
    for (_, id, provider) in &sessions {
        if requested_sessions.contains(id)
            && let Some(provider) = provider
        {
            dismissed_providers.insert(provider.clone());
        }
    }
    for (entity, id, provider) in sessions {
        if requested_sessions.contains(&id)
            || provider.is_some_and(|provider| dismissed_providers.contains(&provider))
        {
            commands.trigger(Cleanup { entity });
            commands.entity(entity).despawn();
        }
    }
    for key in dismissed_providers {
        if !tombstones
            .iter()
            .any(|(kind, id)| *kind == key.kind && *id == key.id)
        {
            commands.spawn((ProviderSessionTombstone, key.kind, key.id));
        }
    }
}
