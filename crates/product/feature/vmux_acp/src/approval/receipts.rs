use bevy_app::{App, Plugin as BevyPlugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::session::{AgentId, Session};
use vmux_ecs::{Active, BaseRevision, Cwd, EntityTarget, OperationError, OperationState, Revision};

use super::grants::GrantCatalog;
use super::{
    Agent, Binding, Explicit, File, Grant, Loaded, Pending, PreparedGrant, Saved, Scope,
    ScopeRequest, Scoped,
};

pub(super) struct ReceiptPlugin;

impl BevyPlugin for ReceiptPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(load)
            .add_observer(scope)
            .add_observer(apply)
            .add_observer(saved);
    }
}

fn load(
    mut receipt: On<Loaded>,
    mut files: Query<&mut File>,
    targets: Query<&EntityTarget<File>>,
    grants: Query<(Entity, &ChildOf, Has<Explicit>), With<Grant>>,
    parents: Query<&ChildOf>,
    mut prepared: MessageWriter<PreparedGrant>,
    mut commands: Commands,
) {
    let receipt = receipt.event_mut();
    if !targets
        .get(receipt.operation)
        .is_ok_and(|target| vmux_ecs::EntityTargetOps(*target).entity() == receipt.file)
    {
        return;
    }
    let Ok(mut file) = files.get_mut(receipt.file) else {
        return;
    };
    if file.read != Some(receipt.operation) {
        return;
    }
    file.read = None;
    let result = std::mem::replace(&mut receipt.result, Ok(Vec::new()));
    let records = match result {
        Ok(records) => records,
        Err(error) => {
            file.loaded = false;
            file.read_failed = true;
            let op_error = OperationError::new(error)
                .unwrap_or_else(|_| OperationError::new("approval read failed").unwrap());
            commands
                .entity(receipt.operation)
                .insert((OperationState::Failed, op_error.clone()));
            commands.entity(receipt.file).insert(op_error);
            return;
        }
    };
    file.loaded = true;
    file.read_failed = false;
    file.fingerprint = receipt.fingerprint;
    commands.entity(receipt.file).remove::<OperationError>();
    commands
        .entity(receipt.operation)
        .insert(OperationState::Succeeded);
    for (entity, parent, explicit) in &grants {
        if explicit {
            continue;
        }
        let Ok(scope) = parents.get(parent.parent()) else {
            continue;
        };
        let Ok(agent) = parents.get(scope.parent()) else {
            continue;
        };
        if agent.parent() == receipt.file {
            commands.entity(entity).despawn();
        }
    }
    for (actor, directory, tool) in records {
        if actor.is_empty()
            || actor != actor.trim().to_ascii_lowercase()
            || tool.is_empty()
            || tool != super::GrantKey(&tool).value()
        {
            continue;
        }
        prepared.write(PreparedGrant {
            file: receipt.file,
            actor,
            directory,
            transient: None,
            tool: Some(tool),
            binding: None,
            explicit: false,
        });
    }
}

fn scope(
    mut receipt: On<Scoped>,
    requests: Query<(
        &ScopeRequest,
        &ChildOf,
        &AgentId,
        &Cwd,
        Option<&OperationState>,
        Option<&Name>,
    )>,
    files: Query<Has<Active>, With<File>>,
    sessions: Query<(&AgentId, &Cwd, Option<&Pending>), With<Session>>,
    mut prepared: MessageWriter<PreparedGrant>,
    mut commands: Commands,
) {
    let receipt = receipt.event_mut();
    let Ok((request, parent, agent, cwd, state, name)) = requests.get(receipt.operation) else {
        return;
    };
    let owner = if request.consent {
        request.file
    } else {
        request.session
    };
    if parent.parent() != owner
        || !files.contains(request.file)
        || matches!(
            state,
            Some(OperationState::Canceled | OperationState::Failed)
        )
    {
        return;
    }
    let binding = match sessions.get(request.session) {
        Ok((found, directory, _))
            if found == agent && directory == cwd && files.get(request.file) == Ok(true) =>
        {
            Some((request.session, agent.0.clone(), cwd.0.clone()))
        }
        _ => None,
    };
    if !request.consent && binding.is_none() {
        commands
            .entity(receipt.operation)
            .remove::<ScopeRequest>()
            .insert(OperationState::Canceled);
        return;
    }
    let path = receipt
        .repository
        .take()
        .or_else(|| receipt.directory.take());
    let transient = if path.is_none() {
        Some(request.session)
    } else {
        None
    };
    if transient.is_some() && !sessions.contains(request.session) {
        commands
            .entity(receipt.operation)
            .remove::<ScopeRequest>()
            .insert((
                OperationState::Failed,
                OperationError::new("approval scope is unavailable").unwrap(),
            ));
        return;
    }
    let directory = match path {
        Some(path) => super::ScopeKey(&path).value(),
        None => super::ScopeKey(&cwd.0).value(),
    };
    let tool = if request.consent {
        name.map(|name| name.as_str().to_string())
    } else {
        None
    };
    prepared.write(PreparedGrant {
        file: request.file,
        actor: agent.0.trim().to_ascii_lowercase(),
        directory,
        transient,
        tool,
        binding,
        explicit: request.consent,
    });
    commands
        .entity(receipt.operation)
        .remove::<ScopeRequest>()
        .insert(OperationState::Succeeded);
    if sessions
        .get(request.session)
        .is_ok_and(|(_, _, pending)| pending.is_some_and(|pending| pending.0 == receipt.operation))
    {
        commands.entity(request.session).remove::<Pending>();
    }
}

fn apply(
    grant: On<PreparedGrant>,
    catalog: GrantCatalog,
    sessions: Query<Option<&Pending>, With<Session>>,
    mut revisions: Query<&mut Revision, With<File>>,
    mut commands: Commands,
) {
    if !revisions.contains(grant.file) {
        return;
    }
    let bind = grant
        .binding
        .as_ref()
        .is_some_and(|(session, _, _)| sessions.contains(*session));
    if grant.binding.is_some() && !bind && (!grant.explicit || grant.transient.is_some()) {
        return;
    }
    if grant
        .transient
        .is_some_and(|session| !sessions.contains(session))
    {
        return;
    }
    let agent = match catalog.agent(grant.file, &grant.actor) {
        Some(agent) => agent,
        None => commands
            .spawn((Agent, AgentId(grant.actor.clone()), ChildOf(grant.file)))
            .id(),
    };
    let scope = match catalog.scope(agent, &grant.directory, grant.transient) {
        Some(scope) => scope,
        None => commands
            .spawn((
                Scope {
                    session: grant.transient,
                },
                Name::new(grant.directory.clone()),
                ChildOf(agent),
            ))
            .id(),
    };
    if bind && let Some((session, actor, cwd)) = &grant.binding {
        if let Ok(Some(pending)) = sessions.get(*session) {
            commands.entity(pending.0).try_despawn();
            commands.entity(*session).remove::<Pending>();
        }
        commands.entity(*session).insert(Binding {
            scope,
            file: grant.file,
            agent: actor.clone(),
            cwd: cwd.clone(),
        });
    }
    let Some(tool) = &grant.tool else {
        return;
    };
    let existing = catalog.rule(scope, tool);
    if existing.is_some() && !grant.explicit {
        return;
    }
    let revision = if grant.explicit && grant.transient.is_none() {
        let Ok(mut revision) = revisions.get_mut(grant.file) else {
            return;
        };
        revision.0 = revision
            .0
            .checked_add(1)
            .expect("approval revision exhausted");
        revision.0
    } else {
        0
    };
    let entity = match existing {
        Some(entity) => entity,
        None => commands
            .spawn((
                Grant,
                Name::new(tool.clone()),
                Revision(revision),
                ChildOf(scope),
            ))
            .id(),
    };
    if grant.explicit {
        commands
            .entity(entity)
            .insert((Explicit, Revision(revision)));
    }
}

#[derive(SystemParam)]
struct Acknowledgments<'w, 's> {
    revisions: Query<'w, 's, &'static Revision>,
    versions: ParamSet<
        'w,
        's,
        (
            Query<'w, 's, (&'static EntityTarget<File>, &'static BaseRevision)>,
            Query<'w, 's, &'static mut BaseRevision>,
        ),
    >,
}

impl Acknowledgments<'_, '_> {
    fn accepts(&mut self, operation: Entity, file: Entity, revision: u64) -> bool {
        self.versions
            .p0()
            .get(operation)
            .is_ok_and(|(target, base)| {
                vmux_ecs::EntityTargetOps(*target).entity() == file && base.0 == revision
            })
            && self
                .revisions
                .get(file)
                .is_ok_and(|current| revision <= current.0)
    }
}

fn saved(
    mut receipt: On<Saved>,
    mut files: Query<&mut File>,
    mut acknowledgments: Acknowledgments,
    rules: Query<(Entity, &ChildOf, &Revision), (With<Grant>, With<Explicit>)>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    let receipt = receipt.event_mut();
    if !acknowledgments.accepts(receipt.operation, receipt.file, receipt.revision) {
        return;
    }
    let Ok(mut file) = files.get_mut(receipt.file) else {
        return;
    };
    if file.write != Some(receipt.operation) {
        return;
    }
    file.write = None;
    match std::mem::replace(&mut receipt.result, Ok(())) {
        Ok(()) => {
            file.fingerprint = receipt.fingerprint;
            file.write_failed = false;
            if let Ok(mut persisted) = acknowledgments.versions.p1().get_mut(receipt.file) {
                persisted.0 = receipt.revision;
            }
            commands
                .entity(receipt.operation)
                .insert(OperationState::Succeeded);
            for (entity, parent, revision) in &rules {
                let Ok(scope) = parents.get(parent.parent()) else {
                    continue;
                };
                let Ok(agent) = parents.get(scope.parent()) else {
                    continue;
                };
                if agent.parent() == receipt.file && revision.0 <= receipt.revision {
                    commands.entity(entity).remove::<Explicit>();
                }
            }
        }
        Err(error) => {
            if error.contains("changed before replacement write") {
                file.loaded = false;
                file.read_failed = false;
                file.write_failed = false;
            } else {
                file.write_failed = true;
            }
            let op_error = OperationError::new(error)
                .unwrap_or_else(|_| OperationError::new("approval write failed").unwrap());
            commands
                .entity(receipt.operation)
                .insert((OperationState::Failed, op_error.clone()));
            commands.entity(receipt.file).insert(op_error);
        }
    }
}
