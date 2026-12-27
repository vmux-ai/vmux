use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_api::service::ServiceMessageSet;
use vmux_api::session::{MemberId, MemberKind, MemberRole};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::{
    EntityTarget, IdentityIndex, IdentityIndexPlugin, IdentityIndexSet, Order, SessionSet,
};

use index::EventIndex;
use native::NativePlugin;
use snapshot::SnapshotPlugin;
pub(super) use transcript::TranscriptCache;
use transcript::TranscriptUpdates;
pub use transcript::{Transcript, Transcripts};
pub use types::{
    ConversationAppendReceived, ConversationEvent, Document, DocumentKind, EventIdentity,
    MaterializedEvent, Member, MessageContent, MessageDelivery, OperationCommitted,
    OperationReceived, SnapshotReceived, TranscriptReadySet,
};
use types::{
    EventContent, ImportedEvent, NativeReceived, OperationEvent, ReplayAlias, SourceBlock,
    TargetBlock,
};
pub(super) use types::{FileHistory, NativeAlias, NativeFileAlias, Retired, SnapshotEvent};

use crate::history::{Applied, Committed, Page, Read, Received, Versions};
use crate::{AgentId, ProviderKind, ProviderSessionId, RunState, Session, SessionId};

mod apply_event;
mod history_index;
mod index;
mod matching;
mod materializer;
mod native;
mod native_append;
mod native_bind;
mod native_splice;
mod patch;
mod record;
mod remap;
mod resize;
mod slice;
mod snapshot;
mod split;
#[cfg(test)]
mod tests;
mod transcript;
mod trim;
mod types;

pub(crate) struct ConversationPlugin;

impl Plugin for ConversationPlugin {
    fn build(&self, app: &mut App) {
        let index = IdentityIndexSet::of::<SessionId, Session>();
        app.add_plugins(IdentityIndexPlugin::<SessionId, Session>::default())
            .configure_sets(
                Update,
                index
                    .after(crate::model::MutationSet)
                    .after(ServiceMessageSet),
            )
            .configure_sets(PostUpdate, index.after(crate::model::CanonicalizeSet))
            .add_plugins((SnapshotPlugin, NativePlugin))
            .add_message::<SnapshotReceived>()
            .add_message::<ConversationAppendReceived>()
            .add_message::<OperationReceived>()
            .add_message::<OperationCommitted>()
            .add_plugins((
                WorkspaceStoredPlugin::<Document>::default(),
                WorkspaceStoredPlugin::<DocumentKind>::default(),
                WorkspaceStoredPlugin::<ConversationEvent>::default(),
                WorkspaceStoredPlugin::<EventIdentity>::default(),
                WorkspaceStoredPlugin::<MessageContent>::default(),
                WorkspaceStoredPlugin::<MaterializedEvent>::default(),
                WorkspaceStoredPlugin::<SnapshotEvent>::default(),
            ))
            .register_type::<MessageDelivery>()
            .register_type::<NativeFileAlias>()
            .add_plugins((
                WorkspaceStoredPlugin::<NativeAlias>::default(),
                WorkspaceStoredPlugin::<FileHistory>::default(),
                WorkspaceStoredPlugin::<ReplayAlias>::default(),
                WorkspaceStoredPlugin::<SourceBlock>::default(),
                WorkspaceStoredPlugin::<TargetBlock>::default(),
                WorkspaceStoredPlugin::<ImportedEvent>::default(),
                WorkspaceStoredPlugin::<OperationEvent>::default(),
                WorkspaceStoredPlugin::<Retired>::default(),
                WorkspaceStoredPlugin::<ProviderKind>::default(),
                WorkspaceStoredPlugin::<ProviderSessionId>::default(),
                WorkspaceStoredPlugin::<Order>::default(),
            ))
            .add_observer(sync_agent)
            .add_systems(
                Update,
                ensure.after(index).before(SessionSet::HistoryPrepare),
            )
            .add_systems(
                Update,
                (
                    collect_snapshots,
                    collect_appends,
                    collect_operations,
                    bevy_ecs::schedule::ApplyDeferred,
                )
                    .chain()
                    .after(ServiceMessageSet)
                    .after(index)
                    .in_set(crate::history::Prepare),
            )
            .add_systems(
                Update,
                (accept, bevy_ecs::schedule::ApplyDeferred, cache_transcripts)
                    .chain()
                    .in_set(crate::history::Ready),
            );
    }
}

fn cache_transcripts(
    updates: TranscriptUpdates,
    mut sessions: Query<(Ref<Children>, Option<&mut TranscriptCache>), With<Session>>,
    mut commands: Commands,
) {
    let mut changed = HashMap::<Entity, Vec<Entity>>::new();
    for (entity, parent) in &updates.changed {
        changed.entry(parent.parent()).or_default().push(entity);
    }
    let mut targets = changed
        .keys()
        .copied()
        .collect::<bevy_ecs::entity::EntityHashSet>();
    targets.extend(updates.changed_children.iter());
    targets.extend(updates.uncached.iter());
    for session in targets {
        let Ok((children, cache)) = sessions.get_mut(session) else {
            continue;
        };
        let changes = changed.remove(&session).unwrap_or_default();
        let Some(mut cache) = cache else {
            let mut cache = TranscriptCache::default();
            updates.rebuild(&mut cache, &children);
            commands.entity(session).try_insert(cache);
            continue;
        };
        if (children.is_changed() && !updates.membership_matches(&cache, &children))
            || changes
                .iter()
                .any(|entity| !updates.update(&mut cache, *entity))
        {
            updates.rebuild(&mut cache, &children);
        }
    }
}

fn ensure(
    sessions: Populated<(Entity, &SessionId, Option<&Children>), Added<Session>>,
    members: Query<&MemberKind, With<Member>>,
    documents: Query<(), With<Document>>,
    mut commands: Commands,
) {
    for (session, id, children) in &sessions {
        let prefix = format!("session:{}", id.0);
        let has_local = children
            .into_iter()
            .flat_map(|children| children.iter())
            .any(|child| {
                members
                    .get(child)
                    .is_ok_and(|kind| *kind == MemberKind::Human)
            });
        if !has_local {
            commands.spawn((
                Member,
                MemberId::local(id),
                Name::new("You"),
                MemberRole::Owner,
                MemberKind::Human,
                ChildOf(session),
            ));
        }
        let has_document = children
            .into_iter()
            .flat_map(|children| children.iter())
            .any(|child| documents.contains(child));
        if !has_document {
            commands.spawn((
                Document,
                DocumentKind::Draft,
                Name::new(format!("{prefix}:draft")),
                ChildOf(session),
            ));
        }
    }
}

fn sync_agent(
    trigger: On<Insert<AgentId>>,
    sessions: Query<(&SessionId, &AgentId, Option<&Children>)>,
    mut members: Query<(&mut MemberId, &mut Name, &mut MemberRole, &MemberKind), With<Member>>,
    mut commands: Commands,
) {
    let session = trigger.entity;
    let Ok((session_id, agent_id, children)) = sessions.get(session) else {
        return;
    };
    let mut found = false;
    for child in children.into_iter().flat_map(|children| children.iter()) {
        let Ok((mut id, mut name, mut role, kind)) = members.get_mut(child) else {
            continue;
        };
        if *kind != MemberKind::Agent {
            continue;
        }
        *id = MemberId::agent(session_id);
        *name = Name::new(agent_id.0.clone());
        *role = MemberRole::Participant;
        found = true;
    }
    if !found {
        commands.spawn((
            Member,
            MemberId::agent(session_id),
            Name::new(agent_id.0.clone()),
            MemberRole::Participant,
            MemberKind::Agent,
            ChildOf(session),
        ));
    }
}

fn collect_snapshots(
    mut snapshots: PopulatedMessageReader<SnapshotReceived>,
    mut commands: Commands,
) {
    for request in snapshots.read() {
        commands.trigger(request.clone());
    }
}

fn collect_appends(
    mut appended: PopulatedMessageReader<ConversationAppendReceived>,
    mut commands: Commands,
) {
    for request in appended.read() {
        commands.trigger(request.clone());
    }
}

fn collect_operations(
    mut received: MessageReader<OperationReceived>,
    mut committed: MessageReader<OperationCommitted>,
    mut commands: Commands,
) {
    for request in received.read() {
        commands.trigger(request.clone());
    }
    for request in committed.read() {
        commands.trigger(OperationReceived(request.0.clone()));
    }
}

fn accept(
    mut received: PopulatedMessageReader<Received>,
    reads: Query<(&ChildOf, &Read, Has<Applied>, Option<&Page>)>,
    sessions: Query<
        (
            &SessionId,
            &ProviderKind,
            &ProviderSessionId,
            &EntityTarget<Read>,
            Option<&RunState>,
        ),
        With<Session>,
    >,
    identities: Res<IdentityIndex<SessionId, Session>>,
    versions: Versions,
    mut committed: MessageWriter<Committed>,
    mut commands: Commands,
) {
    for request in received.read() {
        let Ok((parent, read, applied, page)) = reads.get(request.operation) else {
            committed.write(Committed {
                operation: request.operation,
                result: Ok(false),
            });
            continue;
        };
        if applied {
            continue;
        }
        let session = parent.parent();
        let valid = sessions
            .get(session)
            .is_ok_and(|(id, kind, provider, pending, state)| {
                identities.identities.entity(id) == Ok(Some(session))
                    && id == &read.session
                    && kind == &read.source.kind
                    && provider == &read.source.id
                    && vmux_ecs::EntityTargetOps(*pending).entity() == request.operation
                    && (!read.failed || matches!(state, Some(RunState::Errored)))
            });
        if !valid || versions.fingerprint(session) != read.fingerprint {
            committed.write(Committed {
                operation: request.operation,
                result: Ok(false),
            });
            continue;
        }
        if let Some(error) = &request.error {
            commands.entity(request.operation).insert(Applied);
            committed.write(Committed {
                operation: request.operation,
                result: Err(error.clone()),
            });
            continue;
        }
        let mut entries = request.entries.clone();
        if let Some(file) = &request.file {
            if file.prefix.len() > 4096
                || file.cursor > file.length
                || file.positions.len() != entries.len()
                || file.positions.windows(2).any(|pair| pair[0] >= pair[1])
                || file
                    .positions
                    .iter()
                    .any(|(offset, _)| *offset >= file.cursor)
            {
                commands.entity(request.operation).insert(Applied);
                committed.write(Committed {
                    operation: request.operation,
                    result: Err("invalid native file positions".into()),
                });
                continue;
            }
        } else if request.tail && entries.iter().all(|(id, _)| id.is_none()) {
            let messages = entries.into_iter().map(|(_, message)| message).collect();
            entries = crate::history::HistoryDiff(&versions.tail(session))
                .unseen(messages)
                .into_iter()
                .map(|message| (None, message))
                .collect();
        } else if request.tail && entries.iter().any(|(id, _)| id.is_none()) {
            commands.entity(request.operation).insert(Applied);
            committed.write(Committed {
                operation: request.operation,
                result: Err("native tail requires an identity for every entry".into()),
            });
            continue;
        }
        commands.trigger(NativeReceived {
            operation: request.operation,
            read: read.clone(),
            entries,
            updated_at: request.updated_at,
            file: request.file.clone(),
            page: page.copied(),
        });
    }
}

impl EventIndex {
    pub(super) fn page_order(
        &self,
        original: &HashSet<Entity>,
        incoming: &[Entity],
        right: Option<Entity>,
    ) -> Option<Vec<(Entity, Order)>> {
        let mut ordered = original.iter().copied().collect::<Vec<_>>();
        ordered.sort_by_key(|entity| self.event_order[entity]);
        for rebuild in [false, true] {
            let mut ranks = HashMap::new();
            let mut changes = Vec::new();
            let mut pending = Vec::new();
            for entity in &ordered {
                let (plain, order) = self.event_order[entity];
                if !rebuild && !plain {
                    ranks.insert(*entity, order as u32);
                } else {
                    pending.push(*entity);
                }
            }
            if !pending.is_empty() {
                let base = ranks.values().copied().max().map_or(u32::MAX / 4, |last| {
                    last.saturating_add(1).max(u32::MAX / 4)
                });
                let step = u64::from(u32::MAX - base) / (pending.len() as u64 + 1) / 2;
                if step == 0 {
                    continue;
                }
                for (position, entity) in pending.into_iter().enumerate() {
                    let rank =
                        u32::try_from(u64::from(base) + (position as u64 + 1) * step).ok()?;
                    ranks.insert(entity, rank);
                    changes.push((entity, Order(rank)));
                }
            }
            let mut new = Vec::new();
            let mut seen = HashSet::new();
            let mut failed = false;
            let mut previous = None;
            for anchor in incoming.iter().copied().chain(right) {
                if !original.contains(&anchor) {
                    if seen.insert(anchor) {
                        new.push(anchor);
                    }
                    continue;
                }
                if !new.is_empty() {
                    let next = *ranks.get(&anchor)?;
                    let left = previous
                        .and_then(|entity| ranks.get(&entity).copied())
                        .or_else(|| {
                            ordered
                                .iter()
                                .position(|entity| *entity == anchor)
                                .and_then(|position| position.checked_sub(1))
                                .and_then(|position| ranks.get(&ordered[position]).copied())
                        });
                    let Some(start) = next.checked_sub(new.len() as u32) else {
                        failed = true;
                        break;
                    };
                    if left.is_some_and(|left| start <= left) {
                        failed = true;
                        break;
                    }
                    for (position, entity) in new.drain(..).enumerate() {
                        changes.push((entity, Order(start + position as u32)));
                    }
                }
                previous = Some(anchor);
            }
            if !failed && !new.is_empty() && right.is_none() {
                let start = if previous.is_some() {
                    ranks
                        .values()
                        .copied()
                        .max()
                        .unwrap_or(u32::MAX / 2)
                        .checked_add(1)
                } else {
                    ranks
                        .values()
                        .copied()
                        .min()
                        .unwrap_or(u32::MAX / 2)
                        .checked_sub(new.len() as u32)
                };
                if let Some(start) = start
                    && start.checked_add(new.len() as u32).is_some()
                {
                    for (position, entity) in new.drain(..).enumerate() {
                        changes.push((entity, Order(start + position as u32)));
                    }
                }
            }
            if !failed && new.is_empty() {
                return Some(changes);
            }
        }
        None
    }
}
