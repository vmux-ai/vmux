use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
pub use vmux_contract::session::Record;
use vmux_contract::session::RecordBundle;
pub use vmux_ecs::revision::{BaseRevision, Revision};
use vmux_ecs::{
    ArchivedAt, CreatedAt, Cwd, Description, EntityTarget, LastActivatedAt, OperationState,
    UnixMillis, Uuid,
};
use vmux_store::SchemaPlugin;

use record::CreationBundle;
pub use record::{Creation, Mutation, MutationKind};
pub use reply::{Committed, Rejected, Rejection};
pub use vmux_contract::session::mutation::Request;

use crate::provider::{Destination, Entry, Generation, Import, Opened, Source};
use crate::{
    AgentConversationTitle, AgentFamily, AgentId, Created, LocalTask, ProviderKind,
    ProviderSessionId, ProviderSessionTombstones, Session, SessionId, Stage, StageChangedAt,
    StageDefinition, StageId, TitlePending,
};

mod record;
mod reply;

pub(crate) struct MutationPlugin;

impl Plugin for MutationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(SchemaPlugin::<MutationStore>::default())
            .register_type::<MutationKind>()
            .register_type::<Creation>()
            .add_message::<Request>()
            .add_message::<Committed>()
            .add_message::<Rejected>()
            .configure_sets(
                Update,
                (ReceiveSet, CommitSet)
                    .chain()
                    .in_set(crate::model::MutationSet),
            )
            .add_systems(
                Update,
                (ApplyDeferred, receive, ApplyDeferred)
                    .chain()
                    .in_set(CommitSet),
            )
            .add_observer(commit)
            .add_observer(verify_lease)
            .add_observer(apply_commit)
            .add_observer(record_commit);
    }
}

#[vmux_store::store(domain = vmux_contract::store::WorkspaceStore, track;
    Cwd,
    Description,
    CreatedAt,
    ArchivedAt,
    LastActivatedAt,
    vmux_ecs::Order,
    Mutation,
    Record,
    Revision,
    BaseRevision,
    Uuid,
)]
struct MutationStore;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ReceiveSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct CommitSet;

#[derive(Event)]
struct VerifyLease {
    request: Request,
    operation: Entity,
    entity: Option<Entity>,
    current: Revision,
    next: Revision,
}

#[derive(Event)]
struct ApplyCommit {
    request: Request,
    entity: Option<Entity>,
    current: Revision,
    next: Revision,
}

fn commit(
    event: On<Request>,
    sessions: Query<(Entity, &SessionId, Option<&Revision>), With<Session>>,
    records: Query<(&Uuid, &Revision, &Mutation, &ChildOf), With<Record>>,
    stages: Query<&StageId, With<StageDefinition>>,
    mut commands: Commands,
) {
    let request = event.event();
    let reject = |reason, expected, actual| Rejected {
        operation: request.operation.clone(),
        session: request.session.clone(),
        reason,
        expected,
        actual,
    };
    if request.operation.trim().is_empty() {
        commands.write_message(reject(Rejection::InvalidOperation, None, None));
        return;
    }
    let mut entity = None;
    for (candidate, id, _) in &sessions {
        if id == &request.session && entity.replace(candidate).is_some() {
            commands.write_message(reject(Rejection::DuplicateSession, None, None));
            return;
        }
    }
    let mut recorded = None;
    for (id, revision, mutation, owner) in &records {
        if id.0 != request.operation {
            continue;
        }
        if entity != Some(owner.parent()) || mutation != &request.mutation || recorded.is_some() {
            commands.write_message(reject(Rejection::OperationConflict, None, None));
            return;
        }
        recorded = Some(*revision);
    }
    if let Some(revision) = recorded {
        commands.write_message(Committed {
            operation: request.operation.clone(),
            session: request.session.clone(),
            revision,
        });
        return;
    }
    let current = entity
        .and_then(|e| sessions.get(e).ok().and_then(|(_, _, rev)| rev))
        .copied()
        .unwrap_or_default();
    if let Some(expected) = request.expected
        && expected != current
    {
        commands.write_message(reject(Rejection::Stale, Some(expected), Some(current)));
        return;
    }
    let Some(next) = current.0.checked_add(1).map(Revision) else {
        commands.write_message(reject(Rejection::RevisionExhausted, None, None));
        return;
    };
    let stage = match (request.mutation.kind == MutationKind::Create)
        .then_some(request.mutation.creation.as_ref())
        .flatten()
    {
        Some(created) => Some(&created.stage),
        None if request.mutation.kind == MutationKind::ChangeStage => {
            request.mutation.stage.as_ref()
        }
        None => None,
    };
    if let Some(stage) = stage
        && !stages.iter().any(|id| id == stage)
    {
        commands.write_message(reject(Rejection::MissingStage, None, None));
        return;
    }
    if let Some(operation) = request.lease {
        commands.trigger(VerifyLease {
            request: request.clone(),
            operation,
            entity,
            current,
            next,
        });
    } else {
        commands.trigger(ApplyCommit {
            request: request.clone(),
            entity,
            current,
            next,
        });
    }
}

fn verify_lease(
    event: On<VerifyLease>,
    operations: Query<(
        &SessionId,
        &Import,
        &ChildOf,
        &EntityTarget<Entry>,
        &Destination,
        Option<&Opened>,
        &OperationState,
        &ProviderKind,
        &ProviderSessionId,
    )>,
    sources: Query<&Generation, With<Source>>,
    entries: Query<(&ChildOf, &ProviderKind, &ProviderSessionId, &AgentId), With<Entry>>,
    nodes: Query<Option<&ChildOf>>,
    tombstones: ProviderSessionTombstones,
    mut commands: Commands,
) {
    let request = &event.request;
    let active = operations.get(event.operation).is_ok_and(
        |(id, import, parent, target, dest, opened, state, kind, sid)| {
            if *id != request.session
                || !matches!(state, OperationState::Pending | OperationState::Running)
            {
                return false;
            }
            let source = parent.parent();
            sources.get(source).is_ok_and(|g| g.0 == import.generation)
                && entries
                    .get(Entity::from(*target))
                    .is_ok_and(|(ep, ek, eid, agent)| {
                        ep.parent() == source
                            && kind == ek
                            && sid == eid
                            && !tombstones
                                .contains_family(&AgentFamily::from(agent.0.as_str()), &sid.0)
                    })
                && nodes.contains(dest.stack)
                && (opened.is_some()
                    || nodes
                        .get(dest.origin)
                        .ok()
                        .flatten()
                        .is_some_and(|p| p.parent() == dest.stack))
                && [dest.pane, dest.space, dest.window]
                    .into_iter()
                    .flatten()
                    .all(|entity| nodes.contains(entity))
        },
    );
    if !active {
        commands.write_message(Rejected {
            operation: request.operation.clone(),
            session: request.session.clone(),
            reason: Rejection::Canceled,
            expected: None,
            actual: None,
        });
        return;
    }
    commands.trigger(ApplyCommit {
        request: request.clone(),
        entity: event.entity,
        current: event.current,
        next: event.next,
    });
}

fn apply_commit(
    event: On<ApplyCommit>,
    stages: Query<(Option<&Stage>, Option<&StageChangedAt>)>,
    mut commands: Commands,
) {
    let request = &event.request;
    let reject = |reason| Rejected {
        operation: request.operation.clone(),
        session: request.session.clone(),
        reason,
        expected: None,
        actual: None,
    };
    let m = &request.mutation;
    let created = (m.kind == MutationKind::Create)
        .then_some(m.creation.as_ref())
        .flatten();
    let entity = match (created, event.entity) {
        (Some(_), Some(_)) => {
            commands.write_message(reject(Rejection::SessionExists));
            return;
        }
        (Some(created), None) => {
            let mut entity =
                commands.spawn(CreationBundle::from((request.session.clone(), created)));
            if created.local {
                entity.insert(LocalTask);
            }
            if let Some(agent) = created.agent.clone() {
                entity.insert(agent);
            }
            entity.id()
        }
        (_, Some(entity)) => entity,
        (_, None) => {
            commands.write_message(reject(Rejection::MissingSession));
            return;
        }
    };
    let mut target = commands.entity(entity);
    match m.kind {
        MutationKind::Create => {}
        MutationKind::Rename => {
            if let Some(n) = &m.name {
                target
                    .insert((Name::new(n.clone()), AgentConversationTitle(n.clone())))
                    .remove::<TitlePending>();
            }
        }
        MutationKind::Describe => {
            if let Some(d) = &m.description {
                target.insert(Description(d.clone()));
            }
        }
        MutationKind::Summarize => {
            if let (Some(t), Some(d)) = (&m.name, &m.description) {
                target
                    .insert((
                        Name::new(t.clone()),
                        AgentConversationTitle(t.clone()),
                        Description(d.clone()),
                    ))
                    .remove::<TitlePending>();
            }
        }
        MutationKind::ChangeWorkspace => {
            if let Some(cwd) = &m.cwd {
                target.insert(Cwd(cwd.clone()));
            }
        }
        MutationKind::BindAgent => {
            if let (Some(agent), Some(cwd)) = (&m.agent, &m.cwd) {
                target.insert((agent.clone(), Cwd(cwd.clone())));
            }
        }
        MutationKind::ChangeStage => {
            if let Some(stage) = &m.stage {
                let current = stages.get(entity).ok();
                if !current.is_some_and(|(c, _)| c.is_some_and(|c| c.0 == *stage)) {
                    let prev = current.and_then(|(_, at)| at).map_or(0, |at| at.0);
                    let next_at = UnixMillis::now().0.max(prev.saturating_add(1));
                    target.insert((Stage(stage.clone()), StageChangedAt(next_at)));
                }
            }
        }
        MutationKind::Archive => match m.archived_at {
            Some(at) => {
                target.insert(ArchivedAt(at.max(1)));
            }
            None => {
                target.remove::<ArchivedAt>();
            }
        },
    }
    target.insert(event.next);
    commands.trigger(RecordCommit {
        entity,
        request: request.clone(),
        current: event.current,
        next: event.next,
        created: created.is_some(),
    });
}

#[derive(EntityEvent)]
struct RecordCommit {
    #[event_target]
    entity: Entity,
    request: Request,
    current: Revision,
    next: Revision,
    created: bool,
}

fn record_commit(event: On<RecordCommit>, mut commands: Commands) {
    let request = &event.request;
    let Ok(record) = RecordBundle::try_from((
        event.entity,
        Uuid(request.operation.clone()),
        event.current,
        event.next,
        CreatedAt(UnixMillis::now().0),
    )) else {
        tracing::error!(
            operation = %request.operation,
            current = event.current.0,
            next = event.next.0,
            "non-advancing revision while recording session commit"
        );
        return;
    };
    commands.spawn((record, request.mutation.clone()));
    if event.created {
        commands.trigger(Created {
            entity: event.entity,
            id: request.session.clone(),
        });
    }
    commands.write_message(Committed {
        operation: request.operation.clone(),
        session: request.session.clone(),
        revision: event.next,
    });
}

fn receive(mut requests: PopulatedMessageReader<Request>, mut commands: Commands) {
    for request in requests.read() {
        commands.queue(request.clone());
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn rename(name: &str) -> Mutation {
        Mutation {
            name: Some(name.into()),
            ..Mutation::from(MutationKind::Rename)
        }
    }

    fn describe(description: &str) -> Mutation {
        Mutation {
            description: Some(description.into()),
            ..Mutation::from(MutationKind::Describe)
        }
    }

    #[test]
    fn exhausted_revision_refuses_the_mutation_without_changing_state_or_adding_a_record() {
        let mut app = App::new();
        app.add_plugins(MutationPlugin);
        let id = SessionId("exhausted".into());
        let entity = app
            .world_mut()
            .spawn((
                Session,
                id.clone(),
                Name::new("Original"),
                Revision(u64::MAX),
            ))
            .id();
        app.world_mut()
            .write_message(Request::from((id, rename("Changed"))));
        app.update();
        assert_eq!(
            app.world().get::<Name>(entity).unwrap().as_str(),
            "Original"
        );
        assert_eq!(
            app.world().get::<Revision>(entity),
            Some(&Revision(u64::MAX))
        );
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<Record>>()
                .iter(app.world())
                .count(),
            0
        );
        let rejected = app
            .world_mut()
            .resource_mut::<Messages<Rejected>>()
            .drain()
            .next()
            .unwrap();
        assert_eq!(rejected.reason, Rejection::RevisionExhausted);
    }

    #[test]
    fn committed_records_replay_creation_and_later_mutations_through_the_same_path() {
        let mut source = App::new();
        source.add_plugins(MutationPlugin);
        source
            .world_mut()
            .spawn((StageDefinition, StageId("active".into())));
        let id = SessionId("replayed".into());
        let changes = [
            Mutation {
                creation: Some(Creation {
                    name: "Initial".into(),
                    description: String::new(),
                    cwd: PathBuf::from("/tmp/project"),
                    agent: None,
                    stage: StageId("active".into()),
                    created_at: 100,
                    activated_at: 100,
                    local: true,
                }),
                ..Mutation::from(MutationKind::Create)
            },
            rename("Final"),
            describe("Committed summary"),
            Mutation {
                archived_at: Some(200),
                ..Mutation::from(MutationKind::Archive)
            },
        ];
        for (base, mutation) in changes.into_iter().enumerate() {
            source.world_mut().write_message(Request {
                lease: None,
                operation: format!("operation-{base}"),
                session: id.clone(),
                expected: Some(Revision(base as u64)),
                mutation,
            });
        }
        source.update();
        let mut replay = Vec::new();
        for (operation, base, mutation) in source
            .world_mut()
            .query_filtered::<(&Uuid, &BaseRevision, &Mutation), With<Record>>()
            .iter(source.world())
        {
            replay.push(Request {
                lease: None,
                operation: operation.0.clone(),
                session: id.clone(),
                expected: Some(Revision(base.0)),
                mutation: mutation.clone(),
            });
        }
        replay.sort_by_key(|request| request.expected.unwrap().0);
        assert_eq!(replay.len(), 4);
        let mut restored = App::new();
        restored.add_plugins(MutationPlugin);
        restored
            .world_mut()
            .spawn((StageDefinition, StageId("active".into())));
        for request in replay {
            restored.world_mut().write_message(request);
        }
        restored.update();
        let (name, description, cwd, archived, revision) = restored
            .world_mut()
            .query_filtered::<(&Name, &Description, &Cwd, &ArchivedAt, &Revision), With<Session>>()
            .single(restored.world())
            .unwrap();
        assert_eq!(name.as_str(), "Final");
        assert_eq!(description.0, "Committed summary");
        assert_eq!(cwd.0, PathBuf::from("/tmp/project"));
        assert_eq!(archived.0, 200);
        assert_eq!(*revision, Revision(4));
    }

    #[test]
    fn expired_import_lease_refuses_new_work_but_keeps_committed_replay_idempotent() {
        let mut app = App::new();
        app.add_plugins(MutationPlugin);
        let id = SessionId("leased".into());
        let entity = app
            .world_mut()
            .spawn((Session, id.clone(), Name::new("Original")))
            .id();
        let request = Request {
            lease: None,
            operation: "committed-before-expiry".into(),
            session: id.clone(),
            expected: Some(Revision(0)),
            mutation: rename("Committed"),
        };
        app.world_mut().write_message(request.clone());
        app.update();
        let description = app.world().get::<Description>(entity).cloned();
        app.world_mut()
            .resource_mut::<Messages<Committed>>()
            .drain()
            .for_each(drop);
        let expired = app
            .world_mut()
            .spawn((id.clone(), vmux_ecs::OperationState::Canceled))
            .id();
        let mut replay = request;
        replay.lease = Some(expired);
        app.world_mut().write_message(replay);
        app.world_mut().write_message(Request {
            lease: Some(expired),
            operation: "refused-after-expiry".into(),
            session: id,
            expected: Some(Revision(1)),
            mutation: describe("Must not commit"),
        });
        app.update();
        assert_eq!(
            app.world().get::<Name>(entity).unwrap().as_str(),
            "Committed"
        );
        assert_eq!(app.world().get::<Description>(entity), description.as_ref());
        assert_eq!(app.world().get::<Revision>(entity), Some(&Revision(1)));
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<Record>>()
                .iter(app.world())
                .count(),
            1
        );
        let committed: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<Committed>>()
            .drain()
            .collect();
        let rejected: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<Rejected>>()
            .drain()
            .collect();
        assert_eq!(committed.len(), 1);
        assert_eq!(committed[0].revision, Revision(1));
        assert_eq!(rejected.len(), 1);
        assert_eq!(rejected[0].reason, Rejection::Canceled);
    }

    #[test]
    fn repeated_and_stale_mutations_cannot_overwrite_a_newer_commit() {
        let mut app = App::new();
        app.add_plugins(MutationPlugin);
        let id = SessionId("task".into());
        let entity = app
            .world_mut()
            .spawn((Session, id.clone(), Name::new("Original")))
            .id();
        let request = Request {
            lease: None,
            operation: "rename".into(),
            session: id.clone(),
            expected: Some(Revision(0)),
            mutation: rename("First"),
        };
        app.world_mut().write_message(request.clone());
        app.update();
        app.world_mut().write_message(Request {
            lease: None,
            operation: "describe".into(),
            session: id.clone(),
            expected: Some(Revision(1)),
            mutation: describe("New"),
        });
        app.update();
        app.world_mut().write_message(request);
        app.world_mut().write_message(Request {
            lease: None,
            operation: "stale".into(),
            session: id,
            expected: Some(Revision(0)),
            mutation: rename("Stale"),
        });
        app.update();
        assert_eq!(app.world().get::<Name>(entity).unwrap().as_str(), "First");
        assert_eq!(app.world().get::<Description>(entity).unwrap().0, "New");
        assert_eq!(app.world().get::<Revision>(entity), Some(&Revision(2)));
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<Record>>()
                .iter(app.world())
                .count(),
            2
        );
        let rejected = app
            .world_mut()
            .resource_mut::<Messages<Rejected>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(rejected[0].reason, Rejection::Stale);
        assert_eq!(rejected[0].expected, Some(Revision(0)));
        assert_eq!(rejected[0].actual, Some(Revision(2)));
    }

    #[test]
    fn ambiguous_identity_and_invalid_stage_leave_no_partial_commit() {
        let mut app = App::new();
        app.add_plugins(MutationPlugin);
        let id = SessionId("duplicate".into());
        let first = app
            .world_mut()
            .spawn((Session, id.clone(), Name::new("First")))
            .id();
        let second = app
            .world_mut()
            .spawn((Session, id.clone(), Name::new("Second")))
            .id();
        app.world_mut()
            .write_message(Request::from((id.clone(), rename("Wrong"))));
        app.update();
        assert_eq!(app.world().get::<Name>(first).unwrap().as_str(), "First");
        assert_eq!(app.world().get::<Name>(second).unwrap().as_str(), "Second");
        app.world_mut().entity_mut(second).despawn();
        app.world_mut().write_message(Request::from((
            id,
            Mutation {
                stage: Some(StageId("missing".into())),
                ..Mutation::from(MutationKind::ChangeStage)
            },
        )));
        app.update();
        assert!(app.world().get::<Revision>(first).is_none());
        assert_eq!(
            app.world_mut()
                .query_filtered::<Entity, With<Record>>()
                .iter(app.world())
                .count(),
            0
        );
    }
}
