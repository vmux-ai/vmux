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
            self.project.as_ref().is_some_and(|project| {
                pending.project_dir
                    == crate::page_context::ProjectDirPath(&project.project_dir).normalize()
            }) || self.boundary.as_ref().is_some_and(|boundary| {
                pending.project_dir
                    == crate::page_context::ProjectDirPath(&boundary.project_dir).normalize()
            }) || selection.is_some_and(|selection| {
                pending.project_dir
                    == crate::page_context::ProjectDirPath(&selection.path).normalize()
            })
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
        let branch = pending.branch.as_str();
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

#[derive(SystemParam)]
struct SectionsProjection<'w, 's> {
    sections: SideSheetSections<'w, 's>,
    changed: Query<'w, 's, (), Changed<SideSheetSectionsExpanded>>,
    removed: RemovedComponents<'w, 's, SideSheetSectionsExpanded>,
}

impl SectionsProjection<'_, '_> {
    fn is_changed(&mut self) -> bool {
        let mut changed = !self.changed.is_empty();
        changed |= !self.removed.is_empty();
        self.removed.clear();
        changed
    }

    fn projects_expanded(&self, pane: Entity) -> bool {
        self.sections.under(pane).projects
    }
}

#[derive(SystemParam)]
struct PendingSelectionProjection<'w, 's> {
    selections: Query<'w, 's, Ref<'static, crate::page_context::PendingWorkspaceSelection>>,
    removed: RemovedComponents<'w, 's, crate::page_context::PendingWorkspaceSelection>,
}

impl PendingSelectionProjection<'_, '_> {
    fn is_changed(&mut self) -> bool {
        let changed = self.selections.iter().any(|p| p.is_changed()) || !self.removed.is_empty();
        self.removed.clear();
        changed
    }

    fn for_tab(
        &self,
        tab: Option<Entity>,
    ) -> Option<crate::page_context::PendingWorkspaceSelection> {
        tab.and_then(|tab| self.selections.get(tab).ok())
            .map(|pending| (*pending).clone())
    }
}

type ActiveSessionLayouts<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Ref<'static, LayoutCef>,
        Option<Ref<'static, PaneTreeProjection>>,
        Option<Ref<'static, ProjectProjection>>,
        Option<Ref<'static, TeamProjection>>,
        Option<&'static ActiveSessionProjection>,
    ),
    With<LayoutCef>,
>;

fn publish(
    layouts: ActiveSessionLayouts,
    mut sections: SectionsProjection,
    focus: crate::stack::FocusedStack,
    mut pending_selections: PendingSelectionProjection,
    mut tasks: TaskProjection,
    mut git: GitSelectionProjection,
    mut commands: Commands,
) {
    let (empty_panes, empty_projects, empty_team) = (
        PaneTreeState::default(),
        TabBoundaryState::default(),
        TeamUiState::default(),
    );
    let tasks_changed = tasks.is_changed();
    let git_changed = git.is_changed();
    let sections_changed = sections.is_changed();
    let pending_changed = pending_selections.is_changed();
    let global_changed =
        tasks_changed || git_changed || sections_changed || pending_changed || focus.is_changed();
    for (entity, owner, panes, projects, team, current) in &layouts {
        let current = if owner.is_added() { None } else { current };
        let projection_changed = panes.as_ref().is_some_and(|v| v.is_changed())
            || projects.as_ref().is_some_and(|v| v.is_changed())
            || team.as_ref().is_some_and(|v| v.is_changed());
        if current.is_some() && !global_changed && !projection_changed {
            continue;
        }
        let panes = panes.as_deref().map_or(&empty_panes, |v| &v.0);
        let projects = projects.as_deref().map_or(&empty_projects, |v| &v.0);
        let team = team.as_deref().map_or(&empty_team, |v| &v.0);
        let pending_selection = pending_selections.for_tab(focus.tab);
        let focused_pane = focus.pane.map(Entity::to_bits);
        let mut session = ActiveSession::from_projections(panes, projects, team).or_else(|| {
            let previous = current?.0.session.as_ref()?;
            let pending = panes.panes.iter().any(|pane| {
                pane.is_active
                    && pane
                        .stacks
                        .iter()
                        .any(|stack| stack.is_active && (stack.url.is_empty() || stack.is_loading))
            });
            (pending
                && panes
                    .panes
                    .iter()
                    .any(|pane| pane.stacks.iter().any(|stack| stack.id == previous.page.id)))
            .then(|| previous.clone())
        });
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
                project.expanded = sections.projects_expanded(Entity::from_bits(active.pane_id));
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
