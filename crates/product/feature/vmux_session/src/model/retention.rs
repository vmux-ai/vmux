use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::session::SessionId;
use vmux_ecs::{ArchivedAt, ExternalIdentityIndex};

use super::{
    ArchiveRequest, Cleanup, CleanupRequest, ProviderArchive, ProviderArchiveCompleted,
    ProviderArchiveRequest, ProviderArchiveWriteRequest, ProviderKind, ProviderSessionId,
    ProviderSessionKey, ProviderSessionRestoreRequest, ProviderSessionTombstone, RetentionSet,
    Session, SourceUpdatedAt,
};

pub(super) struct RetentionPlugin;

impl Plugin for RetentionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ArchiveSequence>()
            .add_message::<ArchiveRequest>()
            .add_message::<ProviderArchiveRequest>()
            .add_message::<ProviderArchiveWriteRequest>()
            .add_message::<ProviderArchiveCompleted>()
            .add_message::<ProviderSessionRestoreRequest>()
            .add_message::<CleanupRequest>()
            .add_systems(
                Update,
                (
                    archive,
                    archive_provider,
                    finish_provider_archives,
                    restore_tombstones,
                    cleanup,
                )
                    .chain()
                    .in_set(RetentionSet),
            );
    }
}

#[derive(Resource, Default)]
struct ArchiveSequence(u64);

struct ArchiveSequenceMut<'a>(&'a mut ArchiveSequence);

impl ArchiveSequenceMut<'_> {
    fn next(&mut self) -> u64 {
        self.0.0 = self.0.0.wrapping_add(1).max(1);
        self.0.0
    }
}

#[derive(Component)]
struct ArchiveWritePending {
    revision: u64,
    in_flight: u64,
}

#[cfg(feature = "app")]
#[derive(SystemParam)]
pub(crate) struct ArchiveWrites<'w, 's> {
    pending: Query<
        'w,
        's,
        (
            &'static ProviderKind,
            &'static ProviderSessionId,
            &'static SourceUpdatedAt,
            Has<ArchivedAt>,
            &'static ArchiveWritePending,
        ),
        (With<ProviderArchive>, With<ArchiveWritePending>),
    >,
    changed: Query<
        'w,
        's,
        (),
        (
            With<ProviderArchive>,
            With<ArchiveWritePending>,
            Or<(
                Changed<ArchiveWritePending>,
                Changed<SourceUpdatedAt>,
                Changed<ArchivedAt>,
            )>,
        ),
    >,
    removed: RemovedComponents<'w, 's, ArchiveWritePending>,
}

#[cfg(feature = "app")]
impl ArchiveWrites<'_, '_> {
    pub(crate) fn is_changed(&mut self) -> bool {
        let removed = self.removed.read().count() > 0;
        !self.changed.is_empty() || removed
    }

    pub(crate) fn archived_at(&self, key: &ProviderSessionKey) -> Option<i64> {
        let mut selected = None;
        for (kind, id, updated, archived, _) in &self.pending {
            if kind != &key.kind || id != &key.id {
                continue;
            }
            if selected.is_some() {
                return None;
            }
            selected = Some(if archived { updated.0.max(1) } else { 0 });
        }
        selected
    }

    pub(crate) fn revision(&self, key: &ProviderSessionKey) -> Option<(u64, bool)> {
        let mut selected = None;
        for (kind, id, _, archived, pending) in &self.pending {
            if kind != &key.kind || id != &key.id {
                continue;
            }
            if selected.is_some() {
                return None;
            }
            selected = Some((pending.revision, archived));
        }
        selected
    }
}

#[derive(SystemParam)]
pub struct ProviderSessionTombstones<'w, 's> {
    tombstones: Query<
        'w,
        's,
        (Entity, &'static ProviderKind, &'static ProviderSessionId),
        With<ProviderSessionTombstone>,
    >,
    index: Option<
        Res<'w, ExternalIdentityIndex<ProviderKind, ProviderSessionId, ProviderSessionTombstone>>,
    >,
    changed: Query<
        'w,
        's,
        (),
        (
            With<ProviderSessionTombstone>,
            Or<(
                Added<ProviderSessionTombstone>,
                Changed<ProviderKind>,
                Changed<ProviderSessionId>,
            )>,
        ),
    >,
    removed: RemovedComponents<'w, 's, ProviderSessionTombstone>,
}

impl ProviderSessionTombstones<'_, '_> {
    pub fn contains_family(&self, family: &crate::AgentFamily, id: &str) -> bool {
        self.tombstones.iter().any(|(_, kind, tid)| {
            tid.0 == id
                && crate::AgentFamily::of(kind.0.strip_prefix("acp:").unwrap_or(&kind.0)) == *family
        })
    }

    pub fn contains(&self, kind: &str, id: &str) -> bool {
        if let Some(index) = self.index.as_deref()
            && self.changed.is_empty()
            && self.removed.is_empty()
        {
            return vmux_ecs::ExternalIdentityIndexOps(index)
                .entity(
                    &ProviderKind(kind.to_string()),
                    &ProviderSessionId(id.to_string()),
                )
                .is_ok_and(|entity| entity.is_some());
        }
        self.tombstones
            .iter()
            .any(|(_, entry_kind, entry_id)| entry_kind.0 == kind && entry_id.0 == id)
    }

    pub fn is_changed(&mut self) -> bool {
        let removed = self.removed.read().count() > 0;
        !self.changed.is_empty() || removed
    }
}

#[derive(SystemParam)]
struct TombstoneMutations<'w, 's> {
    tombstones: Query<
        'w,
        's,
        (Entity, &'static ProviderKind, &'static ProviderSessionId),
        With<ProviderSessionTombstone>,
    >,
    commands: Commands<'w, 's>,
}

impl TombstoneMutations<'_, '_> {
    fn cleanup(&mut self, entity: Entity) {
        self.commands.trigger(Cleanup { entity });
        self.commands.entity(entity).despawn();
    }

    fn dismiss(&mut self, keys: impl IntoIterator<Item = ProviderSessionKey>) {
        let mut seen = HashSet::new();
        for key in keys {
            if !seen.insert(key.clone()) {
                continue;
            }
            if self
                .tombstones
                .iter()
                .any(|(_, kind, id)| *kind == key.kind && *id == key.id)
            {
                continue;
            }
            self.commands
                .spawn((ProviderSessionTombstone, key.kind, key.id));
        }
    }

    fn restore(&mut self, keys: impl IntoIterator<Item = ProviderSessionKey>) {
        let targets: HashSet<ProviderSessionKey> = keys.into_iter().collect();
        if targets.is_empty() {
            return;
        }
        for (entity, kind, id) in &self.tombstones {
            if targets.contains(&ProviderSessionKey::from_components(kind, id)) {
                self.commands.entity(entity).despawn();
            }
        }
    }
}

fn archive(
    mut requests: MessageReader<ArchiveRequest>,
    mut mutations: MessageWriter<crate::mutation::Request>,
) {
    for request in requests.read() {
        mutations.write(crate::mutation::Request::local(
            request.id.clone(),
            crate::mutation::Mutation::archive(request.archived_at),
        ));
    }
}

fn archive_provider(
    mut requests: MessageReader<ProviderArchiveRequest>,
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
            ProviderSessionKey::from_components(&request.kind, &request.id),
            request,
        );
    }
    for request in latest.into_values() {
        let next_archived_at = request.source_updated_at.max(1);
        let entity =
            match vmux_ecs::ExternalIdentityIndexOps(&index).entity(&request.kind, &request.id) {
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
                let revision = ArchiveSequenceMut(&mut sequence).next();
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
            let revision = ArchiveSequenceMut(&mut sequence).next();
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
    mut completed: MessageReader<ProviderArchiveCompleted>,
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
    mut requests: MessageReader<ProviderSessionRestoreRequest>,
    mut tombstones: TombstoneMutations,
) {
    for request in requests.read() {
        tombstones.restore(request.keys.iter().cloned());
    }
}

fn cleanup(
    mut requests: MessageReader<CleanupRequest>,
    sessions: Query<
        (
            Entity,
            &SessionId,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        With<Session>,
    >,
    mut tombstones: TombstoneMutations,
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
                    .map(|(kind, id)| ProviderSessionKey::from_components(kind, id)),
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
            tombstones.cleanup(entity);
        }
    }
    tombstones.dismiss(dismissed_providers);
}
