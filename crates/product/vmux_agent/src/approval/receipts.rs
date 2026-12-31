use std::mem;

use bevy_app::{App, Plugin as BevyPlugin};
use bevy_ecs::prelude::*;
use vmux_contract::session::{AgentId, Session};
use vmux_ecs::{Active, BaseRevision, Cwd, EntityTarget, OperationError, OperationState, Revision};

use super::{
    Agent, Binding, Explicit, File, Grant, Loaded, Pending, PendingScope, PreparedGrant, Saved,
    Scope, Scoped,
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
    let result = mem::replace(&mut receipt.result, Ok(Vec::new()));
    let records = match result {
        Ok(records) => records,
        Err(error) => {
            file.loaded = false;
            file.read_failed = true;
            let op_error = OperationError::try_from(error)
                .unwrap_or_else(|_| OperationError("approval read failed".to_string()));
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
            || tool != String::from(super::GrantKey(&tool))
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
        &PendingScope,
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
            .remove::<PendingScope>()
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
            .remove::<PendingScope>()
            .insert((
                OperationState::Failed,
                OperationError("approval scope is unavailable".to_string()),
            ));
        return;
    }
    let directory = match path {
        Some(path) => String::from(super::ScopeKey(&path)),
        None => String::from(super::ScopeKey(&cwd.0)),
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
        .remove::<PendingScope>()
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
    agents: Query<(Entity, &ChildOf, &AgentId), With<Agent>>,
    scopes: Query<(Entity, &ChildOf, &Scope, &Name)>,
    rules: Query<(Entity, &ChildOf, &Name), With<Grant>>,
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
    if (grant.binding.is_some() && !bind && (!grant.explicit || grant.transient.is_some()))
        || grant
            .transient
            .is_some_and(|session| !sessions.contains(session))
    {
        return;
    }
    let agent = agents
        .iter()
        .find(|(_, p, a)| p.parent() == grant.file && a.0 == grant.actor)
        .map(|(entity, ..)| entity)
        .unwrap_or_else(|| {
            commands
                .spawn((Agent, AgentId(grant.actor.clone()), ChildOf(grant.file)))
                .id()
        });
    let scope = scopes
        .iter()
        .find(|(_, p, s, name)| {
            p.parent() == agent && name.as_str() == grant.directory && s.session == grant.transient
        })
        .map(|(entity, ..)| entity)
        .unwrap_or_else(|| {
            commands
                .spawn((
                    Scope {
                        session: grant.transient,
                    },
                    Name::new(grant.directory.clone()),
                    ChildOf(agent),
                ))
                .id()
        });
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
    let existing = rules
        .iter()
        .find(|(_, p, name)| p.parent() == scope && name.as_str() == tool)
        .map(|(entity, ..)| entity);
    if existing.is_some() && !grant.explicit {
        return;
    }
    let revision = if grant.explicit && grant.transient.is_none() {
        let Ok(mut revision) = revisions.get_mut(grant.file) else {
            return;
        };
        let Some(next) = revision.0.checked_add(1) else {
            tracing::error!("approval revision exhausted");
            return;
        };
        revision.0 = next;
        next
    } else {
        0
    };
    let entity = existing.unwrap_or_else(|| {
        commands
            .spawn((
                Grant,
                Name::new(tool.clone()),
                Revision(revision),
                ChildOf(scope),
            ))
            .id()
    });
    if grant.explicit {
        commands
            .entity(entity)
            .insert((Explicit, Revision(revision)));
    }
}

fn saved(
    mut receipt: On<Saved>,
    mut files: Query<(&mut File, &Revision)>,
    mut versions: ParamSet<(
        Query<(&EntityTarget<File>, &BaseRevision)>,
        Query<&mut BaseRevision>,
    )>,
    rules: Query<(Entity, &ChildOf, &Revision), (With<Grant>, With<Explicit>)>,
    parents: Query<&ChildOf>,
    mut commands: Commands,
) {
    let receipt = receipt.event_mut();
    let accepted = versions
        .p0()
        .get(receipt.operation)
        .is_ok_and(|(target, base)| {
            vmux_ecs::EntityTargetOps(*target).entity() == receipt.file
                && base.0 == receipt.revision
        });
    if !accepted {
        return;
    }
    let Ok((mut file, current_revision)) = files.get_mut(receipt.file) else {
        return;
    };
    if receipt.revision > current_revision.0 || file.write != Some(receipt.operation) {
        return;
    }
    file.write = None;
    match mem::replace(&mut receipt.result, Ok(())) {
        Ok(()) => {
            file.fingerprint = receipt.fingerprint;
            file.write_failed = false;
            if let Ok(mut persisted) = versions.p1().get_mut(receipt.file) {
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
            let op_error = OperationError::try_from(error)
                .unwrap_or_else(|_| OperationError("approval write failed".to_string()));
            commands
                .entity(receipt.operation)
                .insert((OperationState::Failed, op_error.clone()));
            commands.entity(receipt.file).insert(op_error);
        }
    }
}
