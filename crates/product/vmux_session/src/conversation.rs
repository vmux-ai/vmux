use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_api::service::ServiceMessageSet;
use vmux_api::session::{MemberId, MemberKind, MemberRole};
use vmux_contract::store::WorkspaceStoredPlugin;
use vmux_ecs::{
    EntityTarget, IdentityIndex, IdentityIndexPlugin, IdentityIndexSet, Order, SessionSet,
};

use native::NativePlugin;
use snapshot::SnapshotPlugin;
#[cfg(test)]
use transcript::TranscriptCache;
pub use transcript::{Transcript, Transcripts};
pub use types::{
    ConversationAppendReceived, ConversationEvent, Document, DocumentKind, EventIdentity,
    MaterializedEvent, Member, MessageContent, MessageDelivery, OperationCommitted,
    OperationReceived, SnapshotReceived, TranscriptReadySet,
};
pub(super) use types::{FileHistory, NativeAlias, NativeFileAlias, Retired, SnapshotEvent};
use types::{ImportedEvent, NativeReceived, OperationEvent, ReplayAlias, SourceBlock, TargetBlock};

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
                transcript::TranscriptCachePlugin,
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
                    ApplyDeferred,
                )
                    .chain()
                    .after(ServiceMessageSet)
                    .after(index)
                    .in_set(crate::history::Prepare),
            )
            .add_systems(
                Update,
                (accept, ApplyDeferred)
                    .chain()
                    .in_set(AcceptSet)
                    .in_set(crate::history::Ready),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct AcceptSet;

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
                MemberId::from((id, MemberKind::Human)),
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
        *id = MemberId::from((session_id, MemberKind::Agent));
        *name = Name::new(agent_id.0.clone());
        *role = MemberRole::Participant;
        found = true;
    }
    if !found {
        commands.spawn((
            Member,
            MemberId::from((session_id, MemberKind::Agent)),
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
                    && Entity::from(*pending) == request.operation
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
            let known = versions.tail(session);
            entries = Vec::from(crate::history::HistoryDiff {
                known: &known,
                incoming: messages,
            })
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
