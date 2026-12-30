use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::Commands;
#[cfg(test)]
use bevy_ecs::system::SystemParam;
use vmux_api::{RoutePattern, VmuxRoute};
use vmux_contract::event::team::{TeamMemberRow, TeamUiState};
use vmux_contract::page::ActiveTaskProjection;
use vmux_contract::team::TeamProjection;
use vmux_ecs::{CascadeRemovePlugin, UiStateWrite};
use vmux_git::state::{CheckedOutBranch, RepositoryName, RepositoryPath};

use crate::cef::{Browser, LayoutCef};
#[cfg(test)]
use crate::event::ActiveTask;
use crate::event::{
    ActiveSession, ActiveSessionState, ActiveWorkspaceProject, PaneTreeState, StackNode,
    TabBoundary, TabBoundaryState,
};
use crate::hosted_page::StackSurface;
use crate::page_context::{PendingWorkspaceSelection, ProjectDirPath};
use crate::side_sheet::SideSheetSectionsExpanded;
use crate::space::{Space, SpaceHierarchy};
use crate::stack::FocusedStack;
use crate::state::LayoutUiState;

use super::{LayoutUiProjectionSet, PaneTreeProjection, ProjectProjection};

pub(super) struct ActiveSessionPlugin;

impl Plugin for ActiveSessionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ActiveSessionRevision>()
            .add_plugins(CascadeRemovePlugin::<LayoutCef, ActiveSessionProjection>::default())
            .add_systems(
                PostUpdate,
                (detect_git_changes, detect_source_changes, derive)
                    .chain()
                    .in_set(LayoutUiProjectionSet::Derive),
            )
            .add_systems(
                PostUpdate,
                (enrich, publish)
                    .chain()
                    .in_set(LayoutUiProjectionSet::Publish),
            );
    }
}

#[derive(Component, Clone, Debug, PartialEq)]
pub(super) struct ActiveSessionProjection(pub(super) ActiveSessionState);

#[derive(Resource, Default)]
struct ActiveSessionRevision(u64);

#[derive(Component)]
struct ActiveSessionSeen(u64);

#[derive(Component)]
struct ActiveSessionDraft(Option<ActiveSession>);

#[derive(Clone)]
pub(super) struct GitPageSelection {
    pub(super) path: String,
    pub(super) name: String,
    pub(super) branch: String,
}

#[cfg(test)]
#[derive(SystemParam)]
pub(super) struct TaskProjection<'w, 's> {
    tasks: Query<'w, 's, &'static ActiveTaskProjection>,
    changed: Query<'w, 's, (), Changed<ActiveTaskProjection>>,
    removed: RemovedComponents<'w, 's, ActiveTaskProjection>,
}

#[cfg(test)]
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

#[derive(QueryData)]
struct ActiveSessionLayoutData {
    entity: Entity,
    owner: Ref<'static, LayoutCef>,
    panes: Option<Ref<'static, PaneTreeProjection>>,
    projects: Option<Ref<'static, ProjectProjection>>,
    team: Option<Ref<'static, TeamProjection>>,
    current: Option<&'static ActiveSessionProjection>,
    seen: Option<&'static ActiveSessionSeen>,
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
        if VmuxRoute::parse(page).is_none() || VmuxRoute::parse(member).is_none() {
            return false;
        }
        RoutePattern::new(page, true).matches(member)
            || RoutePattern::new(member, true).matches(page)
    }

    pub(super) fn project_workspace(
        &mut self,
        projects: &TabBoundaryState,
        selection: Option<&GitPageSelection>,
        pending: Option<&PendingWorkspaceSelection>,
        focused: bool,
    ) {
        let pending_matches = pending.is_some_and(|pending| {
            self.project.as_ref().is_some_and(|project| {
                pending.project_dir == String::from(ProjectDirPath(&project.project_dir))
            }) || self.boundary.as_ref().is_some_and(|boundary| {
                pending.project_dir == String::from(ProjectDirPath(&boundary.project_dir))
            }) || selection.is_some_and(|selection| {
                pending.project_dir == String::from(ProjectDirPath(&selection.path))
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

fn detect_git_changes(
    changed: Query<
        (),
        (
            With<Browser>,
            Or<(
                Changed<RepositoryPath>,
                Changed<RepositoryName>,
                Changed<CheckedOutBranch>,
            )>,
        ),
    >,
    mut removed_paths: RemovedComponents<RepositoryPath>,
    mut removed_names: RemovedComponents<RepositoryName>,
    mut removed_branches: RemovedComponents<CheckedOutBranch>,
    mut revision: ResMut<ActiveSessionRevision>,
) {
    let paths_removed = !removed_paths.is_empty();
    removed_paths.clear();
    let names_removed = !removed_names.is_empty();
    removed_names.clear();
    let branches_removed = !removed_branches.is_empty();
    removed_branches.clear();
    if !changed.is_empty() || paths_removed || names_removed || branches_removed {
        revision.0 = revision.0.wrapping_add(1);
    }
}

fn detect_source_changes(
    tasks: Query<(), Changed<ActiveTaskProjection>>,
    mut removed_tasks: RemovedComponents<ActiveTaskProjection>,
    sections: Query<(), Changed<SideSheetSectionsExpanded>>,
    mut removed_sections: RemovedComponents<SideSheetSectionsExpanded>,
    selections: Query<(), Changed<PendingWorkspaceSelection>>,
    mut removed_selections: RemovedComponents<PendingWorkspaceSelection>,
    focus: FocusedStack,
    mut revision: ResMut<ActiveSessionRevision>,
) {
    let tasks_removed = !removed_tasks.is_empty();
    removed_tasks.clear();
    let sections_removed = !removed_sections.is_empty();
    removed_sections.clear();
    let selections_removed = !removed_selections.is_empty();
    removed_selections.clear();
    if !tasks.is_empty()
        || tasks_removed
        || !sections.is_empty()
        || sections_removed
        || !selections.is_empty()
        || selections_removed
        || focus.is_changed()
    {
        revision.0 = revision.0.wrapping_add(1);
    }
}

fn derive(
    layouts: Query<ActiveSessionLayoutData, With<LayoutCef>>,
    revision: Res<ActiveSessionRevision>,
    tasks: Query<&ActiveTaskProjection>,
    mut commands: Commands,
) {
    let (empty_panes, empty_projects, empty_team) = (
        PaneTreeState::default(),
        TabBoundaryState::default(),
        TeamUiState::default(),
    );
    for ActiveSessionLayoutDataItem {
        entity,
        owner,
        panes,
        projects,
        team,
        current,
        seen,
    } in &layouts
    {
        let current = if owner.is_added() { None } else { current };
        let seen = if owner.is_added() { None } else { seen };
        let global_changed = seen.is_none_or(|seen| seen.0 != revision.0);
        let projection_changed = panes.as_ref().is_some_and(|v| v.is_changed())
            || projects.as_ref().is_some_and(|v| v.is_changed())
            || team.as_ref().is_some_and(|v| v.is_changed());
        if current.is_some() && !global_changed && !projection_changed {
            continue;
        }
        let panes = panes.as_deref().map_or(&empty_panes, |v| &v.0);
        let projects = projects.as_deref().map_or(&empty_projects, |v| &v.0);
        let team = team.as_deref().map_or(&empty_team, |v| &v.0);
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
            let stack = Entity::from_bits(active.page.id);
            active.task = tasks.get(stack).ok().map(|projection| projection.0.clone());
        }
        commands
            .entity(entity)
            .insert((ActiveSessionDraft(session), ActiveSessionSeen(revision.0)));
    }
}

fn enrich(
    mut drafts: Populated<(&mut ActiveSessionDraft, Option<&ProjectProjection>), With<LayoutCef>>,
    focus: FocusedStack,
    selections: Query<&PendingWorkspaceSelection>,
    surfaces: StackSurface,
    git_pages: Query<
        (
            &ChildOf,
            &RepositoryPath,
            &RepositoryName,
            &CheckedOutBranch,
        ),
        With<Browser>,
    >,
    spaces: SpaceHierarchy,
    expanded: Query<&SideSheetSectionsExpanded, With<Space>>,
) {
    let empty_projects = TabBoundaryState::default();
    let pending_selection = focus.tab.and_then(|tab| selections.get(tab).ok());
    let focused_pane = focus.pane.map(Entity::to_bits);
    for (mut draft, projects) in &mut drafts {
        let Some(active) = draft.0.as_mut() else {
            continue;
        };
        let stack = Entity::from_bits(active.page.id);
        let selection = surfaces.current(stack).and_then(|surface| {
            let (parent, path, name, branch) = git_pages.get(surface).ok()?;
            (parent.parent() == stack).then(|| GitPageSelection {
                path: path.0.clone(),
                name: name.0.clone(),
                branch: branch.0.clone(),
            })
        });
        let projects = projects.map_or(&empty_projects, |v| &v.0);
        active.project_workspace(
            projects,
            selection.as_ref(),
            pending_selection,
            focused_pane == Some(active.pane_id),
        );
        if let Some(project) = active.project.as_mut() {
            let pane = Entity::from_bits(active.pane_id);
            project.expanded = spaces
                .get(pane)
                .and_then(|space| expanded.get(space).ok())
                .copied()
                .unwrap_or_default()
                .projects;
        }
    }
}

fn publish(
    drafts: Populated<
        (
            Entity,
            &ActiveSessionDraft,
            Option<&ActiveSessionProjection>,
            Ref<LayoutCef>,
        ),
        With<LayoutCef>,
    >,
    mut commands: Commands,
) {
    for (entity, draft, current, owner) in &drafts {
        commands.entity(entity).remove::<ActiveSessionDraft>();
        let event = ActiveSessionState {
            session: draft.0.clone(),
        };
        let current = if owner.is_added() { None } else { current };
        if current.is_some_and(|current| current.0 == event) {
            continue;
        }
        commands
            .entity(entity)
            .insert(ActiveSessionProjection(event.clone()));
        commands.trigger(UiStateWrite::<LayoutUiState>::from_event(entity, &event));
    }
}
