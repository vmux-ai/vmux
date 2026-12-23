use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::ClientMessage;
use vmux_ecs::agent::AgentContinuationRequest;
use vmux_ecs::service::ServiceRequest;
use vmux_ecs::{Cwd, EntityTarget};
use vmux_git::worktree::CheckoutInfo;
use vmux_layout::tab::{Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable};
use vmux_layout::worktree::{GeneratedTabName, TabWorktreeActivation, TabWorktreeReady};
use vmux_session::{Session, SessionId};

pub(super) use candidates::ExistingWorktreeCandidates;
pub(super) use selection::AgentWorkspacePicker;
pub(crate) use selection::PendingWorkspacePicker;
use selection::WorkspaceSelectionPlugin;

mod candidates;
mod selection;
#[cfg(test)]
mod tests;

pub(super) struct WorkspaceAgentPlugin;

impl Plugin for WorkspaceAgentPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ServiceRequest>()
            .add_message::<AgentContinuationRequest>()
            .add_plugins(WorkspaceSelectionPlugin);
    }
}

#[derive(Component, Clone, Debug)]
#[component(storage = "SparseSet")]
pub struct PendingProject(pub PathBuf);

#[derive(Component, Clone, Copy)]
#[component(storage = "SparseSet")]
pub struct RepositoryNeedsWorktree;

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct AgentWorkspaceState<'w, 's> {
    pub(super) tabs: Query<'w, 's, &'static mut Tab>,
    pub(super) worktrees: Query<'w, 's, &'static TabWorktree>,
    pub(super) workspaces: Query<'w, 's, &'static TabWorkspace>,
    pub(super) pending_projects: Query<'w, 's, &'static PendingProject>,
    sessions: Query<'w, 's, (&'static SessionId, &'static mut Cwd), With<Session>>,
    session_targets: Query<'w, 's, &'static EntityTarget<Session>>,
    child_of: Query<'w, 's, &'static ChildOf>,
}

impl AgentWorkspaceState<'_, '_> {
    pub(super) fn session(&self, agent: Entity) -> Option<(Entity, String, PathBuf)> {
        let entity = self.ancestor_session(agent)?;
        let (id, cwd) = self.sessions.get(entity).ok()?;
        Some((entity, id.0.clone(), cwd.0.clone()))
    }

    pub(super) fn session_directory(&self, entity: Entity, id: &str) -> Option<PathBuf> {
        let (sid, cwd) = self.sessions.get(entity).ok()?;
        (sid.0 == id).then(|| cwd.0.clone())
    }

    pub(super) fn set_session_directory(&mut self, entity: Entity, id: &str, directory: &Path) {
        if let Ok((sid, mut cwd)) = self.sessions.get_mut(entity)
            && sid.0 == id
        {
            cwd.0 = directory.to_path_buf();
        }
    }

    pub(super) fn activate_worktree(
        &mut self,
        tab_entity: Entity,
        agent_entity: Entity,
        project_dir: &Path,
        activation: TabWorktreeActivation,
        commands: &mut Commands,
    ) -> Result<(PathBuf, Option<ClientMessage>), String> {
        let execution_dir = activation.execution_dir.clone();
        self.bind_tab(tab_entity, project_dir, &execution_dir)?;
        commands
            .entity(tab_entity)
            .insert((
                TabWorkspace {
                    project_dir: project_dir.to_string_lossy().into_owned(),
                },
                activation.metadata,
                activation.ready,
                TabDirDecided,
            ))
            .remove::<PendingProject>()
            .remove::<RepositoryNeedsWorktree>()
            .remove::<TabWorktreeUnavailable>();
        let rebind = self.rebind_acp_workspace(agent_entity, &execution_dir);
        Ok((execution_dir, rebind))
    }

    pub(super) fn activate_directory(
        &mut self,
        tab_entity: Entity,
        agent_entity: Entity,
        project_dir: &Path,
        execution_dir: &Path,
        commands: &mut Commands,
    ) -> Result<Option<ClientMessage>, String> {
        self.bind_tab(tab_entity, project_dir, execution_dir)?;
        commands
            .entity(tab_entity)
            .insert((
                TabWorkspace {
                    project_dir: project_dir.to_string_lossy().into_owned(),
                },
                TabDirDecided,
            ))
            .remove::<PendingProject>()
            .remove::<RepositoryNeedsWorktree>()
            .remove::<TabWorktree>()
            .remove::<TabWorktreeReady>()
            .remove::<TabWorktreeUnavailable>();
        Ok(self.rebind_acp_workspace(agent_entity, execution_dir))
    }

    fn activate_selected(
        &mut self,
        tab_entity: Entity,
        agent_entity: Entity,
        selected: &Path,
        commands: &mut Commands,
    ) -> Result<(PathBuf, Option<ClientMessage>, bool), String> {
        let is_git = selected.join(".git").exists();
        let needs_worktree = if is_git {
            CheckoutInfo::try_from(selected).map_err(|error| {
                format!("selected project has invalid Git metadata: {}", error.0)
            })?;
            !CheckoutInfo::is_linked(selected)
        } else {
            false
        };
        let rebind =
            self.activate_directory(tab_entity, agent_entity, selected, selected, commands)?;
        if needs_worktree {
            commands.entity(tab_entity).insert(RepositoryNeedsWorktree);
        }
        Ok((selected.to_path_buf(), rebind, is_git))
    }

    fn bind_tab(
        &mut self,
        tab_entity: Entity,
        project_dir: &Path,
        execution_dir: &Path,
    ) -> Result<(), String> {
        let mut tab = self
            .tabs
            .get_mut(tab_entity)
            .map_err(|_| String::from("tab not found"))?;
        tab.startup_dir = Some(execution_dir.to_string_lossy().into_owned());
        if GeneratedTabName::from(tab.name.as_str()).0
            && let Some(name) = project_dir.file_name().and_then(|name| name.to_str())
            && !name.is_empty()
        {
            tab.name = name.to_string();
        }
        Ok(())
    }

    fn rebind_acp_workspace(&mut self, agent_entity: Entity, cwd: &Path) -> Option<ClientMessage> {
        let ancestor = self.ancestor_session(agent_entity)?;
        let (session_id, mut session_cwd) = self.sessions.get_mut(ancestor).ok()?;
        session_cwd.0 = cwd.to_path_buf();
        Some(ClientMessage::RebindAcpWorkspace {
            sid: session_id.0.clone(),
            cwd: cwd.to_string_lossy().into_owned(),
        })
    }

    fn ancestor_session(&self, mut entity: Entity) -> Option<Entity> {
        loop {
            if let Ok(target) = self.session_targets.get(entity) {
                return Some(vmux_ecs::EntityTargetOps(*target).entity());
            }
            entity = self.child_of.get(entity).ok()?.parent();
        }
    }
}
