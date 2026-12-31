use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::Commands;
#[cfg(test)]
use bevy_ecs::system::SystemParam;
use vmux_api::{RouteMatch, RoutePattern, VmuxRoute};
use vmux_contract::event::team::TeamUiState;
use vmux_contract::page::ActiveTaskProjection;
use vmux_contract::team::TeamProjection;
use vmux_ecs::{CascadeRemovePlugin, UiStateWrite};
use vmux_git::state::{CheckedOutBranch, RepositoryName, RepositoryPath};

use crate::cef::{Browser, LayoutCef};
use crate::event::{
    ActiveSession, ActiveSessionState, ActiveWorkspaceProject, PaneTreeState, TabBoundary,
    TabBoundaryState,
};
#[cfg(test)]
use crate::event::{ActiveTask, StackNode};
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

impl TryFrom<(&PaneTreeState, &TabBoundaryState, &TeamUiState)> for ActiveSession {
    type Error = ();

    fn try_from(
        (panes, projects, team): (&PaneTreeState, &TabBoundaryState, &TeamUiState),
    ) -> Result<Self, Self::Error> {
        let pane = panes
            .panes
            .iter()
            .find(|pane| pane.is_active)
            .or_else(|| panes.panes.first())
            .ok_or(())?;
        let page = pane
            .stacks
            .iter()
            .find(|stack| stack.is_active && !stack.url.is_empty())
            .ok_or(())?
            .clone();
        let agent = page
            .agent_id
            .as_deref()
            .and_then(|agent_id| {
                team.members.iter().find(|member| {
                    !member.is_user
                        && member.id == agent_id
                        && VmuxRoute::try_from(page.url.as_str()).is_ok()
                        && VmuxRoute::try_from(member.url.as_str()).is_ok()
                        && (bool::from(RouteMatch(
                            RoutePattern::from((page.url.as_str(), true)),
                            &member.url,
                        )) || bool::from(RouteMatch(
                            RoutePattern::from((member.url.as_str(), true)),
                            &page.url,
                        )))
                })
            })
            .or_else(|| {
                team.members
                    .iter()
                    .filter(|member| !member.is_user && !member.url.is_empty())
                    .find(|member| {
                        page.url.trim_end_matches('/') == member.url.trim_end_matches('/')
                    })
            })
            .cloned();
        Ok(Self {
            task: None,
            agent,
            project: ActiveWorkspaceProject::try_from(projects).ok(),
            boundary: projects.boundary.clone(),
            page,
            pane_id: pane.id,
        })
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
        let mut session = ActiveSession::try_from((panes, projects, team))
            .ok()
            .or_else(|| {
                let previous = current?.0.session.as_ref()?;
                let pending = panes.panes.iter().any(|pane| {
                    pane.is_active
                        && pane.stacks.iter().any(|stack| {
                            stack.is_active && (stack.url.is_empty() || stack.is_loading)
                        })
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

impl
    From<(
        ActiveSession,
        &TabBoundaryState,
        Option<&GitPageSelection>,
        Option<&PendingWorkspaceSelection>,
        bool,
    )> for ActiveSession
{
    fn from(
        (mut active, projects, selection, pending_selection, is_focused_pane): (
            ActiveSession,
            &TabBoundaryState,
            Option<&GitPageSelection>,
            Option<&PendingWorkspaceSelection>,
            bool,
        ),
    ) -> Self {
        let pending_matches = pending_selection.is_some_and(|pending| {
            active.project.as_ref().is_some_and(|project| {
                pending.project_dir == String::from(ProjectDirPath(&project.project_dir))
            }) || active.boundary.as_ref().is_some_and(|boundary| {
                pending.project_dir == String::from(ProjectDirPath(&boundary.project_dir))
            }) || selection.is_some_and(|selection| {
                pending.project_dir == String::from(ProjectDirPath(&selection.path))
            })
        });
        if let Some(selection) = selection {
            active.project = Some(ActiveWorkspaceProject::from((
                projects,
                selection.path.as_str(),
                selection.name.as_str(),
                selection.branch.as_str(),
            )));
            let boundary = active.boundary.get_or_insert_with(TabBoundary::default);
            boundary.effective_dir.clone_from(&selection.path);
            boundary.project_dir.clone_from(&selection.path);
            boundary.repository.clone_from(&selection.name);
            boundary.is_git_repo = true;
            boundary.branch.clone_from(&selection.branch);
        }
        if is_focused_pane
            && pending_matches
            && let Some(pending) = pending_selection
        {
            if let Some(project) = active.project.as_mut() {
                project.branch.clone_from(&pending.branch);
            }
            if let Some(boundary) = active.boundary.as_mut() {
                boundary.branch.clone_from(&pending.branch);
            }
        }
        active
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
        let Some(active) = draft.0.take() else {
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
        let is_focused = focused_pane == Some(active.pane_id);
        let mut active = ActiveSession::from((
            active,
            projects,
            selection.as_ref(),
            pending_selection,
            is_focused,
        ));
        if let Some(project) = active.project.as_mut() {
            let pane = Entity::from_bits(active.pane_id);
            project.expanded = spaces
                .get(pane)
                .and_then(|space| expanded.get(space).ok())
                .copied()
                .unwrap_or_default()
                .projects;
        }
        draft.0 = Some(active);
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
