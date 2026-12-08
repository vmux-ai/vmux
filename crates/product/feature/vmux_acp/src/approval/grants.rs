use std::collections::BTreeSet;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{Active, Cwd, OperationState};
use vmux_session::{AgentId, Session};

use super::{Agent, Binding, Explicit, File, Grant, Scope, ScopeRequest};

#[derive(SystemParam)]
pub struct Grants<'w, 's> {
    files: Query<'w, 's, (Entity, &'static File, Has<Active>)>,
    records: Records<'w, 's>,
    sessions:
        Query<'w, 's, (&'static AgentId, &'static Cwd, Option<&'static Binding>), With<Session>>,
    requests: Query<
        'w,
        's,
        (
            &'static ScopeRequest,
            &'static AgentId,
            &'static Cwd,
            &'static Name,
            &'static OperationState,
        ),
    >,
}

impl Grants<'_, '_> {
    pub fn active(&self) -> Option<Entity> {
        for (entity, _, active) in &self.files {
            if active {
                return Some(entity);
            }
        }
        None
    }

    pub fn allows(&self, session: Entity, tool: &str) -> bool {
        let key = super::GrantKey(tool).value();
        !key.is_empty() && self.keys(session).contains(key.as_str())
    }

    pub fn count(&self, session: Entity) -> u32 {
        u32::try_from(self.keys(session).len()).unwrap_or(u32::MAX)
    }

    fn keys(&self, session: Entity) -> BTreeSet<&str> {
        let mut keys = BTreeSet::new();
        let Ok((agent, cwd, binding)) = self.sessions.get(session) else {
            return keys;
        };
        if agent.0.trim().is_empty() {
            return keys;
        }
        let Some(file) = self.active() else {
            return keys;
        };
        for (request, actor, directory, name, state) in &self.requests {
            if request.consent
                && request.file == file
                && request.session == session
                && actor == agent
                && directory == cwd
                && !matches!(state, OperationState::Failed | OperationState::Canceled)
            {
                keys.insert(name.as_str());
            }
        }
        let Some(binding) = binding else {
            return keys;
        };
        if binding.file != file || binding.agent != agent.0 || binding.cwd != cwd.0 {
            return keys;
        }
        let Ok((parent, scope, _)) = self.records.scopes.get(binding.scope) else {
            return keys;
        };
        if scope.session.is_some_and(|owner| owner != session) {
            return keys;
        }
        let Ok((root, actor)) = self.records.agents.get(parent.parent()) else {
            return keys;
        };
        if root.parent() != file || actor.0 != agent.0.trim().to_ascii_lowercase() {
            return keys;
        }
        let Ok((_, store, _)) = self.files.get(file) else {
            return keys;
        };
        for (parent, name, explicit) in &self.records.rules {
            if parent.parent() == binding.scope
                && (store.loaded || explicit || scope.session.is_some())
            {
                keys.insert(name.as_str());
            }
        }
        keys
    }
}

#[derive(SystemParam)]
pub(crate) struct Records<'w, 's> {
    agents: Query<'w, 's, (&'static ChildOf, &'static AgentId), With<Agent>>,
    scopes: Query<'w, 's, (&'static ChildOf, &'static Scope, &'static Name)>,
    rules: Query<'w, 's, (&'static ChildOf, &'static Name, Has<Explicit>), With<Grant>>,
}

impl Records<'_, '_> {
    #[cfg_attr(not(feature = "app"), allow(dead_code))]
    pub(crate) fn records(&self, file: Entity) -> Vec<(&str, &str, &str)> {
        let mut records = Vec::new();
        for (parent, name, _) in &self.rules {
            let Ok((parent, scope, directory)) = self.scopes.get(parent.parent()) else {
                continue;
            };
            if scope.session.is_some() {
                continue;
            }
            let Ok((parent, agent)) = self.agents.get(parent.parent()) else {
                continue;
            };
            if parent.parent() == file {
                records.push((agent.0.as_str(), directory.as_str(), name.as_str()));
            }
        }
        records
    }
}

#[derive(SystemParam)]
pub(super) struct GrantCatalog<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    agents: Query<'w, 's, (Entity, &'static ChildOf, &'static AgentId), With<Agent>>,
    scopes: Query<'w, 's, (Entity, &'static ChildOf, &'static Scope, &'static Name)>,
    rules: Query<'w, 's, (Entity, &'static ChildOf, &'static Name), With<Grant>>,
}

impl GrantCatalog<'_, '_> {
    pub(super) fn agent(&self, file: Entity, actor: &str) -> Option<Entity> {
        let children = self.children.get(file).ok()?;
        let mut found = None;
        for child in children.iter() {
            let Ok((entity, parent, agent)) = self.agents.get(child) else {
                continue;
            };
            if parent.parent() == file && agent.0 == actor {
                found = Some(entity);
            }
        }
        found
    }

    pub(super) fn scope(
        &self,
        agent: Entity,
        directory: &str,
        transient: Option<Entity>,
    ) -> Option<Entity> {
        let children = self.children.get(agent).ok()?;
        let mut found = None;
        for child in children.iter() {
            let Ok((entity, parent, scope, name)) = self.scopes.get(child) else {
                continue;
            };
            if parent.parent() == agent && name.as_str() == directory && scope.session == transient
            {
                found = Some(entity);
            }
        }
        found
    }

    pub(super) fn rule(&self, scope: Entity, tool: &str) -> Option<Entity> {
        let children = self.children.get(scope).ok()?;
        let mut found = None;
        for child in children.iter() {
            let Ok((entity, parent, name)) = self.rules.get(child) else {
                continue;
            };
            if parent.parent() == scope && name.as_str() == tool {
                found = Some(entity);
            }
        }
        found
    }
}
