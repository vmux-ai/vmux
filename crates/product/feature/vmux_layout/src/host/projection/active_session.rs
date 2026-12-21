use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::Changed;
use bevy::prelude::*;
use vmux_ecs::event::team::{TeamMemberRow, TeamUiState};
use vmux_ecs::page::ActiveTaskProjection;

use crate::cef::{Browser, LayoutCef};
use crate::event::{
    ActiveSession, ActiveSessionState, ActiveTask, ActiveWorkspaceProject, PaneTreeState,
    StackNode, TabBoundary, TabBoundaryState,
};
use crate::hosted_page::StackSurface;
use crate::side_sheet::{SideSheetSections, SideSheetSectionsExpanded};
use crate::state::LayoutUiState;

use super::{LayoutUiProjectionSet, PaneTreeProjection, ProjectProjection};
use vmux_ecs::team::TeamProjection;

pub(super) struct ActiveSessionPlugin;

impl Plugin for ActiveSessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(retire)
            .add_systems(PostUpdate, publish.in_set(LayoutUiProjectionSet::Derive));
    }
}

#[derive(Component, Clone, Debug, PartialEq)]
pub(super) struct ActiveSessionProjection(pub(super) ActiveSessionState);

struct RetainedActiveSession(Option<ActiveSession>);

impl From<(&ActiveSessionProjection, &PaneTreeState)> for RetainedActiveSession {
    fn from((projection, panes): (&ActiveSessionProjection, &PaneTreeState)) -> Self {
        let Some(previous) = projection.0.session.as_ref() else {
            return Self(None);
        };
        let pending = panes.panes.iter().any(|pane| {
            pane.is_active
                && pane
                    .stacks
                    .iter()
                    .any(|stack| stack.is_active && (stack.url.is_empty() || stack.is_loading))
        });
        if !pending {
            return Self(None);
        }
        for pane in &panes.panes {
            for stack in &pane.stacks {
                if stack.id == previous.page.id {
                    return Self(Some(previous.clone()));
                }
            }
        }
        Self(None)
    }
}

impl ActiveSession {
    fn from_projections(
        panes: &PaneTreeState,
        projects: &TabBoundaryState,
        team: &TeamUiState,
    ) -> Option<Self> {
        let pane = panes
            .panes
            .iter()
            .find(|pane| pane.is_active)
            .or_else(|| panes.panes.first())?;
        let page = pane
            .stacks
            .iter()
            .find(|stack| stack.is_active && !stack.url.is_empty())?
            .clone();
        Some(Self {
            task: None,
            agent: Self::agent_for(&page, &team.members),
            project: ActiveWorkspaceProject::active(projects),
            boundary: projects.boundary.clone(),
            page,
            pane_id: pane.id,
        })
    }

    pub(super) fn agent_for(page: &StackNode, team: &[TeamMemberRow]) -> Option<TeamMemberRow> {
        if let Some(agent_id) = page.agent_id.as_deref()
            && let Some(agent) = team
                .iter()
                .find(|member| !member.is_user && member.id == agent_id)
            && Self::same_page_family(&page.url, &agent.url)
        {
            return Some(agent.clone());
        }
        team.iter()
            .filter(|member| !member.is_user && !member.url.is_empty())
            .find(|member| page.url.trim_end_matches('/') == member.url.trim_end_matches('/'))
            .cloned()
    }

    fn same_page_family(page: &str, member: &str) -> bool {
        let Some(page) = vmux_api::VmuxRoute::parse(page) else {
            return false;
        };
        let Some(member) = vmux_api::VmuxRoute::parse(member) else {
            return false;
        };
        page.in_subtree(&member) || member.in_subtree(&page)
    }

    pub(super) fn project_workspace(
        &mut self,
        projects: &TabBoundaryState,
        selection: Option<&GitPageSelection>,
        pending: Option<&crate::page_context::PendingWorkspaceSelection>,
        focused: bool,
    ) {
        let pending_matches = pending.is_some_and(|pending| {
            let pending = crate::page_context::PendingWorkspaceSelectionOps(pending);
            self.project
                .as_ref()
                .is_some_and(|project| pending.matches_project_dir(&project.project_dir))
                || self
                    .boundary
                    .as_ref()
                    .is_some_and(|boundary| pending.matches_project_dir(&boundary.project_dir))
                || selection.is_some_and(|selection| pending.matches_project_dir(&selection.path))
        });
        if let Some(selection) = selection {
            self.project = ActiveWorkspaceProject::viewed(
                projects,
                &selection.path,
                &selection.name,
                &selection.branch,
            );
            let boundary = self.boundary.get_or_insert_with(TabBoundary::default);
            boundary.effective_dir.clone_from(&selection.path);
            boundary.project_dir.clone_from(&selection.path);
            boundary.repository.clone_from(&selection.name);
            boundary.is_git_repo = true;
            boundary.branch.clone_from(&selection.branch);
        }
        if !focused || !pending_matches {
            return;
        }
        let Some(pending) = pending else {
            return;
        };
        let branch = crate::page_context::PendingWorkspaceSelectionOps(pending).branch();
        if let Some(project) = self.project.as_mut() {
            project.branch = branch.to_string();
        }
        if let Some(boundary) = self.boundary.as_mut() {
            boundary.branch = branch.to_string();
        }
    }
}

#[derive(SystemParam)]
pub(super) struct TaskProjection<'w, 's> {
    tasks: Query<'w, 's, &'static ActiveTaskProjection>,
    changed: Query<'w, 's, (), Changed<ActiveTaskProjection>>,
    removed: RemovedComponents<'w, 's, ActiveTaskProjection>,
}

#[derive(Clone)]
pub(super) struct GitPageSelection {
    pub(super) path: String,
    pub(super) name: String,
    pub(super) branch: String,
}

#[derive(SystemParam)]
struct GitSelectionProjection<'w, 's> {
    surfaces: StackSurface<'w, 's>,
    pages: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static vmux_git::state::RepositoryPath,
            &'static vmux_git::state::RepositoryName,
            &'static vmux_git::state::CheckedOutBranch,
        ),
        With<Browser>,
    >,
    changed: Query<
        'w,
        's,
        (),
        (
            With<Browser>,
            Or<(
                Changed<vmux_git::state::RepositoryPath>,
                Changed<vmux_git::state::RepositoryName>,
                Changed<vmux_git::state::CheckedOutBranch>,
            )>,
        ),
    >,
    removed_paths: RemovedComponents<'w, 's, vmux_git::state::RepositoryPath>,
    removed_names: RemovedComponents<'w, 's, vmux_git::state::RepositoryName>,
    removed_branches: RemovedComponents<'w, 's, vmux_git::state::CheckedOutBranch>,
}

impl GitSelectionProjection<'_, '_> {
    fn is_changed(&mut self) -> bool {
        let mut changed = !self.changed.is_empty();
        changed |= Self::drain_removed(&mut self.removed_paths);
        changed |= Self::drain_removed(&mut self.removed_names);
        changed |= Self::drain_removed(&mut self.removed_branches);
        changed
    }

    fn drain_removed<T: Component>(removed: &mut RemovedComponents<T>) -> bool {
        let changed = !removed.is_empty();
        removed.clear();
        changed
    }

    fn page(&self, page: &StackNode) -> Option<GitPageSelection> {
        let stack = Entity::from_bits(page.id);
        let surface = self.surfaces.current(stack)?;
        let (parent, path, name, branch) = self.pages.get(surface).ok()?;
        (parent.parent() == stack).then(|| GitPageSelection {
            path: path.0.clone(),
            name: name.0.clone(),
            branch: branch.0.clone(),
        })
    }
}

impl TaskProjection<'_, '_> {
    pub(super) fn is_changed(&mut self) -> bool {
        let mut changed = !self.changed.is_empty();
        changed |= !self.removed.is_empty();
        self.removed.clear();
        changed
    }

    pub(super) fn task(&self, page: &StackNode) -> Option<ActiveTask> {
        let stack = Entity::from_bits(page.id);
        self.tasks
            .get(stack)
            .ok()
            .map(|projection| projection.0.clone())
    }
}

fn publish(
    layouts: Query<
        (
            Entity,
            Ref<LayoutCef>,
            Option<Ref<PaneTreeProjection>>,
            Option<Ref<ProjectProjection>>,
            Option<Ref<TeamProjection>>,
            Option<&ActiveSessionProjection>,
        ),
        With<LayoutCef>,
    >,
    sections: SideSheetSections,
    changed_sections: Query<(), Changed<SideSheetSectionsExpanded>>,
    mut removed_sections: RemovedComponents<SideSheetSectionsExpanded>,
    focus: crate::stack::FocusedStack,
    pending_selections: Query<Ref<crate::page_context::PendingWorkspaceSelection>>,
    mut removed_pending_selections: RemovedComponents<
        crate::page_context::PendingWorkspaceSelection,
    >,
    mut tasks: TaskProjection,
    mut git: GitSelectionProjection,
    mut commands: Commands,
) {
    let empty_panes = PaneTreeState::default();
    let empty_projects = TabBoundaryState::default();
    let empty_team = TeamUiState::default();
    let tasks_changed = tasks.is_changed();
    let git_changed = git.is_changed();
    let section_removed = removed_sections.read().count() > 0;
    let sections_changed = !changed_sections.is_empty() || section_removed;
    let pending_selection_changed = pending_selections
        .iter()
        .any(|pending| pending.is_changed())
        || !removed_pending_selections.is_empty();
    removed_pending_selections.clear();
    for (entity, owner, panes, projects, team, current) in &layouts {
        let current = if owner.is_added() { None } else { current };
        let projection_changed = panes.as_ref().is_some_and(|value| value.is_changed())
            || projects.as_ref().is_some_and(|value| value.is_changed())
            || team.as_ref().is_some_and(|value| value.is_changed());
        if current.is_some()
            && !tasks_changed
            && !git_changed
            && !projection_changed
            && !sections_changed
            && !pending_selection_changed
            && !focus.is_changed()
        {
            continue;
        }
        let panes = panes
            .as_deref()
            .map(|projection| &projection.0)
            .unwrap_or(&empty_panes);
        let projects = projects
            .as_deref()
            .map(|projection| &projection.0)
            .unwrap_or(&empty_projects);
        let team = team
            .as_deref()
            .map(|projection| &projection.0)
            .unwrap_or(&empty_team);
        let pending_selection = focus.tab.and_then(|tab| {
            pending_selections
                .get(tab)
                .ok()
                .map(|pending| (*pending).clone())
        });
        let focused_pane = focus.pane.map(Entity::to_bits);
        let mut session = match ActiveSession::from_projections(panes, projects, team) {
            Some(active) => Some(active),
            None => current.and_then(|current| RetainedActiveSession::from((current, panes)).0),
        };
        if let Some(active) = session.as_mut() {
            active.task = tasks.task(&active.page);
            let selection = git.page(&active.page);
            active.project_workspace(
                projects,
                selection.as_ref(),
                pending_selection.as_ref(),
                focused_pane == Some(active.pane_id),
            );
            if let Some(project) = active.project.as_mut() {
                project.expanded = sections.under(Entity::from_bits(active.pane_id)).projects;
            }
        }
        let event = ActiveSessionState { session };
        if current.is_some_and(|current| current.0 == event) {
            continue;
        }
        commands
            .entity(entity)
            .insert(ActiveSessionProjection(event.clone()));
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity, &event,
        ));
    }
}

fn retire(removed: On<Remove<LayoutCef>>, mut commands: Commands) {
    commands
        .entity(removed.event_target())
        .try_remove::<ActiveSessionProjection>();
}
