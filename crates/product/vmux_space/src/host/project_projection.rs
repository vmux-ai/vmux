use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use ron::ser;
use vmux_api::layout::{TabBoundary, TabBoundaryState, WorkspaceBranch};
use vmux_api::space::ProjectRowKind;
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::layout::projection::ProjectProjection;
use vmux_contract::layout::space::{FocusedSpace, Space};
use vmux_contract::layout::stack::FocusedStack;
use vmux_contract::layout::surface::LayoutCef;
use vmux_contract::layout::tab::{PendingWorkspaceSelection, ProjectDirPath, TabWorktree};
use vmux_contract::layout::window::{FocusedWindow, WindowHierarchy};
use vmux_contract::layout::{ProjectionReceipt, StateRevision};
use vmux_ecs::page::PageReady;
use vmux_ecs::ui::UiIpcReady;
use vmux_ecs::{CascadeRemovePlugin, LayoutProjectionSet};
use vmux_git::worktree::RepoInfo;
use vmux_git::{RepoInfoCache, RepoInfoLeaseReleased};
use vmux_path::DisplayPath;

use super::project::{ExpandedProjectDirs, SpaceLayoutProjects};

pub struct SpaceProjectProjectionPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ProjectionPhase {
    Select,
    Build,
    Publish,
}

impl Plugin for SpaceProjectProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CascadeRemovePlugin::<
            LayoutCef,
            (ProjectionReceipt<TabBoundaryState>, ProjectSelectionReceipt),
        >::default())
            .configure_sets(
                PostUpdate,
                (
                    ProjectionPhase::Select,
                    ProjectionPhase::Build,
                    ProjectionPhase::Publish,
                )
                    .chain()
                    .in_set(LayoutProjectionSet::Source),
            )
            .add_systems(PostUpdate, mark_dirty.before(LayoutProjectionSet::Source))
            .add_systems(
                PostUpdate,
                (
                    select_target.in_set(ProjectionPhase::Select),
                    ApplyDeferred
                        .after(ProjectionPhase::Select)
                        .before(ProjectionPhase::Build),
                    build_snapshot.in_set(ProjectionPhase::Build),
                    ApplyDeferred
                        .after(ProjectionPhase::Build)
                        .before(ProjectionPhase::Publish),
                    publish_snapshot.in_set(ProjectionPhase::Publish),
                ),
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

#[derive(Component)]
#[component(storage = "SparseSet")]
struct PendingProjectProjection {
    revision: u64,
    page_ready_changed: bool,
    selection: Option<ProjectProjectionSelection>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct BuiltProjectSnapshot(TabBoundaryState);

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

fn select_target(
    focused: FocusedWindow,
    hierarchy: WindowHierarchy,
    layouts: Query<
        (
            Entity,
            Ref<PageReady>,
            Has<UiIpcReady>,
            Ref<LayoutCef>,
            Option<&ProjectionReceipt<TabBoundaryState>>,
            Option<&ProjectSelectionReceipt>,
        ),
        With<LayoutCef>,
    >,
    browsers: Option<NonSend<Browsers>>,
    revision: Single<&StateRevision>,
    focus: FocusedStack,
    pending: Query<&PendingWorkspaceSelection>,
    mut commands: Commands,
) {
    let selection = focus.tab.and_then(|tab| {
        let pending = pending.get(tab).ok()?;
        Some(ProjectProjectionSelection {
            tab,
            revision: pending.revision,
        })
    });
    let entity = if hierarchy.is_empty() {
        layouts.iter().next().map(|(entity, ..)| entity)
    } else if let Some(window) = focused.entity() {
        layouts
            .iter()
            .find_map(|(entity, ..)| (hierarchy.get(entity) == Some(window)).then_some(entity))
    } else {
        None
    };
    let Some(entity) = entity else {
        return;
    };
    let Ok((_, ready, surface_ready, owner, receipt, selection_receipt)) = layouts.get(entity)
    else {
        return;
    };
    let available = surface_ready
        || browsers
            .as_ref()
            .is_some_and(|browsers| can_emit_to(browsers, &entity));
    if !available {
        return;
    }
    let force = match selection_receipt {
        Some(receipt) => owner.is_added() || receipt.0 != selection,
        None => true,
    };
    let page_ready_changed = ready.is_changed() || owner.is_added();
    let revision = revision.0;
    if !force && !page_ready_changed && receipt.is_some_and(|receipt| receipt.revision == revision)
    {
        return;
    }
    commands.entity(entity).insert(PendingProjectProjection {
        revision,
        page_ready_changed,
        selection,
    });
}

fn build_snapshot(
    targets: Populated<Entity, With<PendingProjectProjection>>,
    focused_space: FocusedSpace,
    spaces: Query<&SpaceLayoutProjects, With<Space>>,
    mut repos: Option<Single<&mut RepoInfoCache>>,
    mut commands: Commands,
) {
    for entity in &targets {
        let mut projects = focused_space
            .entity()
            .and_then(|space| spaces.get(space).ok())
            .map(|rows| rows.0.clone())
            .unwrap_or_default();
        for row in &mut projects {
            let path = if row.display_path.is_empty() {
                &row.path
            } else {
                &row.display_path
            };
            row.display_path = DisplayPath::from(Path::new(path)).0;
        }
        let mut boundary = projects
            .iter()
            .find(|r| r.depth == 0 && r.is_active)
            .map(|row| TabBoundary {
                effective_dir: row.path.clone(),
                project_dir: row.path.clone(),
                source: "project".to_string(),
                branch: row.branch.clone(),
                ..Default::default()
            });
        let mut branches = Vec::new();
        if let Some(cache) = repos.as_mut() {
            let cache = cache.bypass_change_detection();
            let _ = RepoInfoLeaseReleased::from((&mut cache.store, entity));
            for row in projects
                .iter_mut()
                .filter(|r| !r.missing && r.kind == ProjectRowKind::Project && r.is_active)
            {
                let Ok(info) =
                    RepoInfo::try_from((&mut cache.store, entity, Path::new(&row.path), true))
                else {
                    continue;
                };
                row.branch.clone_from(&info.branch);
                let Ok(relative) = Path::new(&row.path).strip_prefix(&info.repo_root) else {
                    continue;
                };
                branches.extend(info.branches.iter().map(|h| {
                    WorkspaceBranch {
                        branch: h.branch.clone(),
                        checkout: h.checkout.as_ref().map_or_else(String::new, |c| {
                            c.join(relative).to_string_lossy().into_owned()
                        }),
                        label: h
                            .checkout
                            .as_deref()
                            .and_then(Path::file_name)
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                    }
                }));
                boundary = Some(TabBoundary {
                    effective_dir: row.path.clone(),
                    project_dir: <&Path>::from(&info)
                        .join(relative)
                        .to_string_lossy()
                        .into_owned(),
                    source: "project".to_string(),
                    repository: String::from(&info),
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
                });
            }
        }
        commands
            .entity(entity)
            .insert(BuiltProjectSnapshot(TabBoundaryState {
                boundary,
                projects,
                branches,
            }));
    }
}

fn publish_snapshot(
    targets: Populated<(
        Entity,
        &PendingProjectProjection,
        &BuiltProjectSnapshot,
        Option<&ProjectionReceipt<TabBoundaryState>>,
    )>,
    focus: FocusedStack,
    tabs: Query<(Option<&PendingWorkspaceSelection>, Option<&TabWorktree>)>,
    mut commands: Commands,
) {
    for (entity, target, snapshot, previous) in &targets {
        let mut payload = snapshot.0.clone();
        if let Some(tab) = focus.tab
            && let Ok((pending, worktree)) = tabs.get(tab)
            && let Some(branch) = pending
                .filter(|p| {
                    !p.branch.is_empty()
                        && payload.boundary.as_ref().is_some_and(|b| {
                            p.project_dir == String::from(ProjectDirPath(&b.project_dir))
                        })
                })
                .map(|p| p.branch.as_str())
                .or_else(|| worktree.map(|w| w.branch.as_str()))
        {
            if let Some(p) = payload.projects.iter_mut().find(|p| p.is_active) {
                p.branch = branch.to_string();
            }
            if let Some(b) = payload.boundary.as_mut() {
                b.branch = branch.to_string();
            }
        }
        let body = ser::to_string(&payload).unwrap_or_default();
        let emit = target.page_ready_changed || previous.is_none_or(|p| p.body != body);
        commands
            .entity(entity)
            .remove::<(PendingProjectProjection, BuiltProjectSnapshot)>()
            .insert((
                ProjectSelectionReceipt(target.selection),
                ProjectionReceipt::<TabBoundaryState>::from((target.revision, body)),
            ));
        if emit {
            commands.entity(entity).insert(ProjectProjection(payload));
        }
    }
}
