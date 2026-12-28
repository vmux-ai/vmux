use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_contract::layout::tab::{Tab, TabWorkspace};
use vmux_contract::session::{LiveViewPolicy, Session};
use vmux_ecs::EntityTarget;

use crate::policy::AcpWorkspacePolicy;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AcpWorkspaceState {
    Bound,
    Unbound,
    PendingWorktree,
    RepositoryNeedsWorktree,
}

#[derive(SystemParam)]
pub(super) struct PromptWorkspace<'w, 's> {
    projects: Query<'w, 's, vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    child_of: Query<'w, 's, &'static ChildOf>,
    session_views: Query<'w, 's, (Entity, &'static EntityTarget<Session>)>,
    tabs: Query<'w, 's, &'static Tab>,
    workspaces: Query<'w, 's, (), With<TabWorkspace>>,
    pending: Query<'w, 's, (), With<vmux_contract::space::PendingProject>>,
    worktrees: Query<'w, 's, (), With<vmux_contract::space::RepositoryNeedsWorktree>>,
}

impl PromptWorkspace<'_, '_> {
    const LIVE_TERMINAL_DIRECTIVE: &'static str = "VMUX LIVE VIEW: Interactive terminal mode is ON. Run user-visible commands via `vmux terminal run` so the user can watch or take over. Control `vmux` CLI calls (ask, project, knowledge, space, bookmark, layout, browser, mcp) still run quietly in the background.";
    const SESSION_TITLE_DIRECTIVE: &'static str = "VMUX SESSION TITLE: On the first turn, call `set_session_title` once with a concise 3-6 word summary title (under 40 characters, matching the user's language) so tabs and breadcrumbs stay scannable. If `set_session_title` is unavailable, skip it silently without mentioning it.";

    #[cfg(test)]
    pub(super) fn prompt(
        policy: &AcpWorkspacePolicy,
        handoff: Option<String>,
        state: Option<AcpWorkspaceState>,
        include_cli_index: bool,
    ) -> Option<String> {
        Self::compose(policy, handoff, state, include_cli_index, None)
    }

    pub(super) fn compose(
        policy: &AcpWorkspacePolicy,
        handoff: Option<String>,
        state: Option<AcpWorkspaceState>,
        include_cli_index: bool,
        live_view: Option<LiveViewPolicy>,
    ) -> Option<String> {
        let workspace_policy = match state {
            Some(AcpWorkspaceState::Bound) | None => None,
            Some(AcpWorkspaceState::Unbound) => Some(policy.unbound.as_str()),
            Some(AcpWorkspaceState::PendingWorktree) => Some(policy.pending_worktree.as_str()),
            Some(AcpWorkspaceState::RepositoryNeedsWorktree) => {
                Some(policy.repository_needs_worktree.as_str())
            }
        };
        let mut context = Vec::new();
        if include_cli_index && !policy.cli_index.trim().is_empty() {
            context.push(policy.cli_index.clone());
        }
        if include_cli_index {
            context.push(Self::SESSION_TITLE_DIRECTIVE.to_string());
        }
        if live_view.is_some_and(|policy| policy.terminal) {
            context.push(Self::LIVE_TERMINAL_DIRECTIVE.to_string());
        }
        if let Some(handoff) = handoff {
            context.push(handoff);
        }
        if let Some(workspace_policy) = workspace_policy {
            context.push(workspace_policy.to_string());
        }
        (!context.is_empty()).then(|| context.join("\n\n"))
    }

    pub(super) fn state(&self, entity: Entity) -> Option<AcpWorkspaceState> {
        let mut current = self
            .session_views
            .iter()
            .find(|(_, target)| vmux_ecs::EntityTargetOps(**target).entity() == entity)
            .map(|(stack, _)| stack)?;
        loop {
            if let Ok(tab) = self.tabs.get(current) {
                let state = match tab.startup_dir.as_deref() {
                    Some(directory)
                        if self
                            .projects
                            .single()
                            .map_err(vmux_profile::ProjectsRootError::from)
                            .and_then(|item| item.path())
                            .is_ok_and(|root| std::path::Path::new(directory) == root) =>
                    {
                        AcpWorkspaceState::Unbound
                    }
                    Some(_) if self.worktrees.contains(current) => {
                        AcpWorkspaceState::RepositoryNeedsWorktree
                    }
                    Some(_) => AcpWorkspaceState::Bound,
                    None if self.workspaces.contains(current) => AcpWorkspaceState::Bound,
                    None if self.pending.contains(current) => AcpWorkspaceState::PendingWorktree,
                    None => AcpWorkspaceState::Unbound,
                };
                return Some(state);
            }
            current = self.child_of.get(current).ok()?.parent();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_injects_live_terminal_directive_only_when_terminal_live_view_is_on() {
        let policy = AcpWorkspacePolicy::bundled();
        let quiet = PromptWorkspace::compose(
            &policy,
            None,
            Some(AcpWorkspaceState::Bound),
            false,
            Some(LiveViewPolicy::quiet()),
        );
        assert!(quiet.is_none());

        let editor_only = PromptWorkspace::compose(
            &policy,
            None,
            Some(AcpWorkspaceState::Bound),
            false,
            Some(LiveViewPolicy {
                editor: true,
                ..LiveViewPolicy::quiet()
            }),
        );
        assert!(editor_only.is_none());

        let terminal_live = PromptWorkspace::compose(
            &policy,
            None,
            Some(AcpWorkspaceState::Bound),
            false,
            Some(LiveViewPolicy {
                terminal: true,
                ..LiveViewPolicy::quiet()
            }),
        )
        .expect("live terminal directive included");
        assert!(terminal_live.contains("vmux terminal run"));
    }
}
