use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use std::result::Result;
pub use vmux_contract::session::Record;
pub use vmux_ecs::revision::{BaseRevision, Revision};
use vmux_ecs::{ArchivedAt, CreatedAt, Cwd, Description, LastActivatedAt, UnixMillis, Uuid};
use vmux_store::SchemaPlugin;

use record::CreationBundle;
pub use record::{Creation, Mutation, MutationKind};
pub use reply::{Committed, Rejected, Rejection};
pub use vmux_contract::session::mutation::Request;

use crate::{
    AgentConversationTitle, Created, LocalTask, Session, SessionId, Stage, StageChangedAt,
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
            .add_observer(commit);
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

#[derive(SystemParam)]
struct Journal<'w, 's> {
    sessions: Query<'w, 's, (Entity, &'static SessionId, Option<&'static Revision>), With<Session>>,
    records: Query<
        'w,
        's,
        (
            &'static Uuid,
            &'static Revision,
            &'static Mutation,
            &'static ChildOf,
        ),
        With<Record>,
    >,
    stages: Query<'w, 's, &'static StageId, With<StageDefinition>>,
    ids: Query<'w, 's, &'static SessionId>,
    imports: crate::provider::ImportLeases<'w, 's>,
}

impl Journal<'_, '_> {
    fn session(&self, id: &SessionId) -> Result<Option<Entity>, Rejection> {
        let mut found = None;
        for (entity, candidate, _) in &self.sessions {
            if candidate != id {
                continue;
            }
            if found.replace(entity).is_some() {
                return Err(Rejection::DuplicateSession);
            }
        }
        Ok(found)
    }

    fn recorded(
        &self,
        request: &Request,
        entity: Option<Entity>,
    ) -> Result<Option<Revision>, Rejection> {
        let mut committed = None;
        for (id, revision, mutation, owner) in &self.records {
            if id.0 != request.operation {
                continue;
            }
            if entity != Some(owner.parent())
                || mutation != &request.mutation
                || committed.is_some()
            {
                return Err(Rejection::OperationConflict);
            }
            committed = Some(*revision);
        }
        Ok(committed)
    }

    fn validate(
        &self,
        request: &Request,
        entity: Option<Entity>,
    ) -> Result<(Revision, Revision), (Rejection, Option<(Revision, Revision)>)> {
        if let Some(operation) = request.lease
            && (self.ids.get(operation) != Ok(&request.session) || !self.imports.active(operation))
        {
            return Err((Rejection::Canceled, None));
        }
        let current = entity
            .and_then(|entity| {
                self.sessions
                    .get(entity)
                    .ok()
                    .and_then(|(_, _, revision)| revision)
            })
            .copied()
            .unwrap_or_default();
        if let Some(expected) = request.expected
            && expected != current
        {
            return Err((Rejection::Stale, Some((expected, current))));
        }
        let next = current.next().ok_or((Rejection::RevisionExhausted, None))?;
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
            && !self.stages.iter().any(|id| id == stage)
        {
            return Err((Rejection::MissingStage, None));
        }
        Ok((current, next))
    }
}

#[derive(SystemParam)]
struct CommitOutput<'w, 's> {
    stages: Query<'w, 's, (Option<&'static Stage>, Option<&'static StageChangedAt>)>,
    commands: Commands<'w, 's>,
    committed: MessageWriter<'w, Committed>,
    rejected: MessageWriter<'w, Rejected>,
}

impl CommitOutput<'_, '_> {
    fn reject(&mut self, request: &Request, reason: Rejection) {
        self.reject_with_revisions(request, reason, None);
    }

    fn reject_with_revisions(
        &mut self,
        request: &Request,
        reason: Rejection,
        stale: Option<(Revision, Revision)>,
    ) {
        self.rejected.write(Rejected {
            operation: request.operation.clone(),
            session: request.session.clone(),
            reason,
            expected: stale.map(|(expected, _)| expected),
            actual: stale.map(|(_, actual)| actual),
        });
    }

    fn commit(&mut self, request: &Request, revision: Revision) {
        self.committed.write(Committed {
            operation: request.operation.clone(),
            session: request.session.clone(),
            revision,
        });
    }

    fn change(&mut self, request: &Request, entity: Entity) {
        match request.mutation.kind {
            MutationKind::Create => {}
            MutationKind::Rename => {
                if let Some(name) = &request.mutation.name {
                    self.commands
                        .entity(entity)
                        .insert((
                            Name::new(name.clone()),
                            AgentConversationTitle(name.clone()),
                        ))
                        .remove::<TitlePending>();
                }
            }
            MutationKind::Describe => {
                if let Some(description) = &request.mutation.description {
                    self.commands
                        .entity(entity)
                        .insert(Description(description.clone()));
                }
            }
            MutationKind::Summarize => {
                if let (Some(title), Some(description)) =
                    (&request.mutation.name, &request.mutation.description)
                {
                    self.commands
                        .entity(entity)
                        .insert((
                            Name::new(title.clone()),
                            AgentConversationTitle(title.clone()),
                            Description(description.clone()),
                        ))
                        .remove::<TitlePending>();
                }
            }
            MutationKind::ChangeWorkspace => {
                if let Some(cwd) = &request.mutation.cwd {
                    self.commands.entity(entity).insert(Cwd(cwd.clone()));
                }
            }
            MutationKind::BindAgent => {
                if let (Some(agent), Some(cwd)) = (&request.mutation.agent, &request.mutation.cwd) {
                    self.commands
                        .entity(entity)
                        .insert((agent.clone(), Cwd(cwd.clone())));
                }
            }
            MutationKind::ChangeStage => {
                let Some(stage) = &request.mutation.stage else {
                    return;
                };
                let current = self.stages.get(entity).ok();
                if current
                    .is_some_and(|(current, _)| current.is_some_and(|current| current.0 == *stage))
                {
                    return;
                }
                let previous = current
                    .and_then(|(_, at)| at)
                    .map(|at| at.0)
                    .unwrap_or_default();
                self.commands.entity(entity).insert((
                    Stage(stage.clone()),
                    StageChangedAt(UnixMillis::now().0.max(previous.saturating_add(1))),
                ));
            }
            MutationKind::Archive => match request.mutation.archived_at {
                Some(at) => {
                    self.commands.entity(entity).insert(ArchivedAt(at.max(1)));
                }
                None => {
                    self.commands.entity(entity).remove::<ArchivedAt>();
                }
            },
        }
    }
}

fn commit(event: On<Request>, journal: Journal, mut output: CommitOutput) {
    let request = event.event();
    if request.operation.trim().is_empty() {
        output.reject(request, Rejection::InvalidOperation);
        return;
    }
    let entity = match journal.session(&request.session) {
        Ok(entity) => entity,
        Err(reason) => {
            output.reject(request, reason);
            return;
        }
    };
    match journal.recorded(request, entity) {
        Ok(Some(revision)) => {
            output.commit(request, revision);
            return;
        }
        Ok(None) => {}
        Err(reason) => {
            output.reject(request, reason);
            return;
        }
    }
    let (current, next) = match journal.validate(request, entity) {
        Ok(revisions) => revisions,
        Err((reason, stale)) => {
            output.reject_with_revisions(request, reason, stale);
            return;
        }
    };
    let created = (request.mutation.kind == MutationKind::Create)
        .then_some(request.mutation.creation.as_ref())
        .flatten();
    let entity = match (created, entity) {
        (Some(_), Some(_)) => {
            output.reject(request, Rejection::SessionExists);
            return;
        }
        (Some(created), None) => {
            let mut entity = output
                .commands
                .spawn(CreationBundle(created).build(request.session.clone()));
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
            output.reject(request, Rejection::MissingSession);
            return;
        }
    };
    output.change(request, entity);
    output.commands.entity(entity).insert(next);
    let record = vmux_contract::session::RecordBundle::try_new(
        entity,
        Uuid(request.operation.clone()),
        current,
        next,
        CreatedAt(UnixMillis::now().0),
    )
    .unwrap();
    output.commands.spawn((record, request.mutation.clone()));
    if request.mutation.kind == MutationKind::Create && request.mutation.creation.is_some() {
        output.commands.trigger(Created {
            entity,
            id: request.session.clone(),
        });
    }
    output.commit(request, next);
}

fn receive(mut requests: PopulatedMessageReader<Request>, mut commands: Commands) {
    for request in requests.read() {
        commands.queue(request.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            .write_message(Request::local(id, Mutation::rename("Changed".into())));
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
            Mutation::create(Creation {
                name: "Initial".into(),
                description: String::new(),
                cwd: std::path::PathBuf::from("/tmp/project"),
                agent: None,
                stage: StageId("active".into()),
                created_at: 100,
                activated_at: 100,
                local: true,
            }),
            Mutation::rename("Final".into()),
            Mutation::describe("Committed summary".into()),
            Mutation::archive(Some(200)),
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
        assert_eq!(cwd.0, std::path::PathBuf::from("/tmp/project"));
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
            mutation: Mutation::rename("Committed".into()),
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
            mutation: Mutation::describe("Must not commit".into()),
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
            mutation: Mutation::rename("First".into()),
        };
        app.world_mut().write_message(request.clone());
        app.update();
        app.world_mut().write_message(Request {
            lease: None,
            operation: "describe".into(),
            session: id.clone(),
            expected: Some(Revision(1)),
            mutation: Mutation::describe("New".into()),
        });
        app.update();
        app.world_mut().write_message(request);
        app.world_mut().write_message(Request {
            lease: None,
            operation: "stale".into(),
            session: id,
            expected: Some(Revision(0)),
            mutation: Mutation::rename("Stale".into()),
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
            .write_message(Request::local(id.clone(), Mutation::rename("Wrong".into())));
        app.update();
        assert_eq!(app.world().get::<Name>(first).unwrap().as_str(), "First");
        assert_eq!(app.world().get::<Name>(second).unwrap().as_str(), "Second");
        app.world_mut().entity_mut(second).despawn();
        app.world_mut().write_message(Request::local(
            id,
            Mutation::change_stage(StageId("missing".into())),
        ));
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
