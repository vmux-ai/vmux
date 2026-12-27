use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::layout::{TabBoundary, TabBoundaryState, WorkspaceBranch};
use vmux_api::space::{ProjectRow, ProjectRowKind};
use vmux_cef::prelude::Browsers;
use vmux_contract::layout::projection::ProjectProjection;
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::layout::surface::LayoutCef;
use vmux_contract::layout::tab::{PendingWorkspaceSelection, ProjectDirPath, TabWorktree};
use vmux_contract::layout::window::{FocusedWindow, WindowHierarchy};
use vmux_contract::layout::{ProjectionReceipt, StateRevision};
use vmux_ecs::page::PageReady;
use vmux_ecs::ui::UiIpcReady;
use vmux_ecs::{CascadeRemovePlugin, LayoutProjectionSet};
use vmux_git::RepoInfoCache;
use vmux_git::worktree::RepoInfo;

use super::project::{ExpandedProjectDirs, SpaceProjects};

pub struct SpaceProjectProjectionPlugin;

impl Plugin for SpaceProjectProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CascadeRemovePlugin::<
            LayoutCef,
            (ProjectionReceipt<TabBoundaryState>, ProjectSelectionReceipt),
        >::default())
            .add_systems(PostUpdate, mark_dirty.before(LayoutProjectionSet::Source))
            .add_systems(
                PostUpdate,
                push_projects.in_set(LayoutProjectionSet::Source),
            );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProjectProjectionSelection {
    tab: Entity,
    revision: u64,
}

#[derive(Component)]
struct ProjectSelectionReceipt(Option<ProjectProjectionSelection>);

fn mark_dirty(
    changed: Query<(), Changed<ExpandedProjectDirs>>,
    mut removed: RemovedComponents<ExpandedProjectDirs>,
    mut revision: Option<Single<&mut StateRevision>>,
) {
    let dirty = !changed.is_empty() || removed.read().count() > 0;
    if dirty && let Some(revision) = revision.as_mut() {
        revision.0 = revision.0.wrapping_add(1);
    }
}

#[derive(SystemParam)]
struct ProjectLayoutTarget<'w, 's> {
    focused: FocusedWindow<'w, 's>,
    hierarchy: WindowHierarchy<'w, 's>,
    layouts: Query<'w, 's, (Entity, Ref<'static, PageReady>, Has<UiIpcReady>), With<LayoutCef>>,
    browsers: Option<NonSend<'w, Browsers>>,
    revision: Single<'w, 's, &'static StateRevision>,
    receipts: Query<
        'w,
        's,
        (
            Ref<'static, LayoutCef>,
            Option<&'static ProjectionReceipt<TabBoundaryState>>,
        ),
    >,
}

impl ProjectLayoutTarget<'_, '_> {
    fn focused_layout(&self) -> Option<(Entity, bool)> {
        let entity = if self.hierarchy.is_empty() {
            self.layouts.iter().next().map(|(entity, _, _)| entity)
        } else if let Some(window) = self.focused.entity() {
            self.layouts.iter().find_map(|(entity, _, _)| {
                (self.hierarchy.get(entity) == Some(window)).then_some(entity)
            })
        } else {
            None
        }?;
        let (_, ready, _) = self.layouts.get(entity).ok()?;
        Some((entity, ready.is_changed()))
    }

    fn available(&self, entity: Entity) -> bool {
        let Ok((_, _, surface_ready)) = self.layouts.get(entity) else {
            return false;
        };
        surface_ready
            || self
                .browsers
                .as_ref()
                .is_some_and(|browsers| browsers.can_emit_to(&entity))
    }

    fn target(&self, force: bool) -> Option<(Entity, u64, bool)> {
        let (entity, ready_changed) = self.focused_layout()?;
        if !self.available(entity) {
            return None;
        }
        let (owner, receipt) = self.receipts.get(entity).ok()?;
        let page_ready_changed = ready_changed || owner.is_added();
        let revision = self.revision.0;
        if !force
            && !page_ready_changed
            && receipt.is_some_and(|receipt| receipt.revision == revision)
        {
            return None;
        }
        Some((entity, revision, page_ready_changed))
    }

    fn changed(&self, entity: Entity, page_ready_changed: bool, body: &str) -> bool {
        let previous = self
            .receipts
            .get(entity)
            .ok()
            .and_then(|(_, receipt)| receipt);
        page_ready_changed || previous.is_none_or(|previous| previous.body != body)
    }
}

#[derive(SystemParam)]
struct ProjectRows<'w, 's> {
    focus: FocusedStack<'w, 's>,
    projects: SpaceProjects<'w, 's>,
    pending: Query<'w, 's, &'static PendingWorkspaceSelection>,
    worktrees: Query<'w, 's, &'static TabWorktree>,
    repos: Option<Single<'w, 's, &'static mut RepoInfoCache>>,
}

impl ProjectRows<'_, '_> {
    fn selection(&self) -> Option<ProjectProjectionSelection> {
        let tab = self.focus.tab?;
        let pending = self.pending.get(tab).ok()?;
        Some(ProjectProjectionSelection {
            tab,
            revision: pending.revision,
        })
    }

    fn snapshot(&mut self, layout: Entity) -> TabBoundaryState {
        let mut projects = self.projects.layout_rows();
        for row in &mut projects {
            let path = if row.display_path.is_empty() {
                &row.path
            } else {
                &row.display_path
            };
            row.display_path = vmux_path::DisplayPath::project(path);
        }
        let mut boundary = projects
            .iter()
            .find(|row| row.depth == 0 && row.is_active)
            .map(|row| TabBoundary {
                effective_dir: row.path.clone(),
                project_dir: row.path.clone(),
                source: "project".to_string(),
                branch: row.branch.clone(),
                ..Default::default()
            });
        let mut branches = Vec::new();
        if let Some(cache) = self.repos.as_mut() {
            let cache = cache.bypass_change_detection();
            cache.store.release(layout);
            for row in projects
                .iter_mut()
                .filter(|r| !r.missing && r.kind == ProjectRowKind::Project && r.is_active)
            {
                if let Some(info) = cache.store.observe_active(layout, Path::new(&row.path)) {
                    row.branch.clone_from(&info.branch);
                    boundary = Self::git_boundary(&info, row, &mut branches).or(boundary);
                }
            }
        }
        self.override_branch(&mut projects, &mut boundary);
        TabBoundaryState {
            boundary,
            projects,
            branches,
        }
    }

    fn git_boundary(
        info: &RepoInfo,
        row: &ProjectRow,
        branches: &mut Vec<WorkspaceBranch>,
    ) -> Option<TabBoundary> {
        let path = Path::new(&row.path);
        let relative = path.strip_prefix(&info.repo_root).ok()?;
        let project_dir = info.main_worktree_root().join(relative);
        branches.reserve(info.branches.len());
        for holder in info.branches.iter() {
            let checkout = holder
                .checkout
                .as_ref()
                .map(|checkout| checkout.join(relative).to_string_lossy().into_owned())
                .unwrap_or_default();
            branches.push(WorkspaceBranch {
                branch: holder.branch.clone(),
                checkout,
                label: holder.checkout_label(),
            });
        }
        Some(TabBoundary {
            effective_dir: row.path.clone(),
            project_dir: project_dir.to_string_lossy().into_owned(),
            source: "project".to_string(),
            repository: info.main_worktree_name(),
            is_git_repo: true,
            is_worktree: info.is_worktree,
            branch: info.branch.clone(),
            base_ref: info.base_ref.clone(),
            uncommitted: info.uncommitted,
            ahead: info.ahead,
            changed_files: info.changed_files,
            insertions: info.insertions,
            deletions: info.deletions,
            ..Default::default()
        })
    }

    fn override_branch(&self, projects: &mut [ProjectRow], boundary: &mut Option<TabBoundary>) {
        let Some(tab) = self.focus.tab else { return };
        let worktree = self.worktrees.get(tab).ok();
        let pending = self.pending.get(tab).ok();
        apply_branch_override(projects, boundary, worktree, pending);
    }
}

fn apply_branch_override(
    projects: &mut [ProjectRow],
    boundary: &mut Option<TabBoundary>,
    worktree: Option<&TabWorktree>,
    pending: Option<&PendingWorkspaceSelection>,
) {
    let mut next_branch = worktree.map(|w| w.branch.as_str());
    if let Some(pending) = pending
        && !pending.branch.is_empty()
        && boundary
            .as_ref()
            .is_some_and(|b| pending.project_dir == String::from(ProjectDirPath(&b.project_dir)))
    {
        next_branch = Some(pending.branch.as_str());
    }
    let Some(branch) = next_branch else { return };
    if let Some(p) = projects.iter_mut().find(|p| p.is_active) {
        p.branch = branch.to_string();
    }
    if let Some(b) = boundary.as_mut() {
        b.branch = branch.to_string();
    }
}

fn push_projects(
    target: ProjectLayoutTarget,
    mut rows: ProjectRows,
    selections: Query<(Ref<LayoutCef>, &ProjectSelectionReceipt)>,
    mut commands: Commands,
) {
    let selection = rows.selection();
    let Some((layout, _)) = target.focused_layout() else {
        return;
    };
    let changed = match selections.get(layout) {
        Ok((owner, receipt)) => owner.is_added() || receipt.0 != selection,
        Err(_) => true,
    };
    let Some((entity, revision, page_ready_changed)) = target.target(changed) else {
        return;
    };
    let payload = rows.snapshot(entity);
    let body = ron::ser::to_string(&payload).unwrap_or_default();
    let emit = target.changed(entity, page_ready_changed, &body);
    commands.entity(entity).insert((
        ProjectSelectionReceipt(selection),
        ProjectionReceipt::<TabBoundaryState>::from((revision, body)),
    ));
    if emit {
        commands.entity(entity).insert(ProjectProjection(payload));
    }
}
