use std::ffi::OsStr;
use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_reflect::prelude::*;
use vmux_contract::event::{ProjectNavigation, ProjectRow, ProjectRowKind, ProjectTreeToggle};
use vmux_contract::git_url::IsGitPageUrl;
use vmux_contract::layout::space::{FocusedSpace, Space, SpaceHierarchy, SpaceId};
use vmux_contract::layout::window::WindowScope;
use vmux_contract::space::SpaceSelectorProjects;
use vmux_ecs::page::PageReady;
use vmux_ecs::{DomainSet, PageMetadata, PipelinePlugin, UiEvent, UiStateWrite};
use vmux_git::state::{Projects, RepositoryUiState};
use vmux_manifest::command::CommandBarProjectRoots;
use vmux_store::Save;

use super::{ProjectCatalogSet, SpaceProjectCatalog};
use crate::platform::DirEntries;
use crate::settings::{SpaceConfig, SpaceKey};

pub(super) struct ProjectOutlinePlugin;

impl Plugin for ProjectOutlinePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
            .add_observer(tree_toggle)
            .add_systems(
                Update,
                (
                    publish_roots
                        .in_set(DomainSet::Command)
                        .after(ProjectCatalogSet),
                    publish_git_projects.after(ProjectCatalogSet),
                    publish_navigation.after(ProjectCatalogSet),
                ),
            );
    }
}

fn tree_toggle(
    trigger: On<UiEvent<ProjectTreeToggle>>,
    space_hierarchy: SpaceHierarchy,
    scope: WindowScope,
    space_ids: Query<&SpaceId>,
    config: Query<&SpaceConfig>,
    mut expanded: Query<&mut ExpandedProjectDirs>,
    mut commands: Commands,
) {
    let Some(space) = space_hierarchy.resolve_pane(&trigger.event().payload.pane_id) else {
        return;
    };
    if trigger.event().page != Entity::PLACEHOLDER
        && scope.current_space(trigger.event().page) != Some(space)
    {
        return;
    }
    let path = &trigger.event().payload.path;
    let collapsed_key = format!("!{path}");
    let is_active = space_ids
        .get(space)
        .ok()
        .and_then(|id| {
            let config = config.iter().next()?;
            SpaceKey::try_from((&SpaceKey(id.0.clone()), &config.spaces))
                .ok()
                .and_then(|key| config.spaces.get(&key.0))
        })
        .and_then(Option::<&str>::from)
        .is_some_and(|active| active == path);
    if let Ok(mut dirs) = expanded.get_mut(space) {
        if let Some(index) = dirs.0.iter().position(|held| held == &collapsed_key) {
            dirs.0.remove(index);
        } else if let Some(index) = dirs.0.iter().position(|held| held == path) {
            dirs.0.remove(index);
            if is_active {
                dirs.0.push(collapsed_key);
            }
        } else if is_active {
            dirs.0.push(collapsed_key);
        } else {
            dirs.0.push(path.to_string());
        }
        return;
    }
    let initial = if is_active {
        collapsed_key
    } else {
        path.to_string()
    };
    commands
        .entity(space)
        .insert(ExpandedProjectDirs(vec![initial]));
}

fn publish_roots(
    focused: FocusedSpace,
    spaces: Query<&SpaceSelectorProjects, With<Space>>,
    mut roots: Single<&mut CommandBarProjectRoots>,
) {
    let projected = focused
        .entity()
        .and_then(|space| spaces.get(space).ok())
        .map(|projects| projects.0.as_slice())
        .unwrap_or_default();
    let mut next = Vec::new();
    let mut active = None;
    for project in projected {
        if project.missing {
            continue;
        }
        if project.is_active {
            active = Some(project.path.clone());
        }
        next.push(project.path.clone());
    }
    let next = CommandBarProjectRoots {
        roots: next,
        active,
    };
    if **roots != next {
        **roots = next;
    }
}

#[derive(Component, Default)]
struct GitProjectsProjection(Vec<ProjectRow>);

impl From<&[ProjectRow]> for GitProjectsProjection {
    fn from(rows: &[ProjectRow]) -> Self {
        Self(
            rows.iter()
                .filter(|row| {
                    row.depth == 0
                        && row.kind == ProjectRowKind::Project
                        && !row.missing
                        && !Path::new(&row.path)
                            .components()
                            .any(|component| component.as_os_str() == OsStr::new(".git"))
                })
                .cloned()
                .collect(),
        )
    }
}

fn publish_git_projects(
    focused: FocusedSpace,
    spaces: Query<&SpaceProjectCatalog, With<Space>>,
    views: Query<(Entity, &PageMetadata, Option<&GitProjectsProjection>), With<PageReady>>,
    mut commands: Commands,
) {
    let mut projection = None;
    for (entity, page, current) in &views {
        if !IsGitPageUrl::from(page.url.as_str()).0 {
            continue;
        }
        let rows = projection.get_or_insert_with(|| {
            let repositories = focused
                .entity()
                .and_then(|space| spaces.get(space).ok())
                .map(|catalog| catalog.repositories.as_slice())
                .unwrap_or_default();
            GitProjectsProjection::from(repositories)
        });
        if current.is_some_and(|current| current.0.as_slice() == rows.0.as_slice()) {
            continue;
        }
        commands
            .entity(entity)
            .insert(GitProjectsProjection(rows.0.clone()));
        commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(
            entity,
            &Projects {
                rows: rows.0.clone(),
            },
        ));
    }
}

#[derive(Component, Default)]
struct ProjectNavigationProjection(Vec<ProjectRow>);

fn publish_navigation(
    focused: FocusedSpace,
    spaces: Query<&SpaceSelectorProjects, With<Space>>,
    views: Query<(
        Entity,
        &PageMetadata,
        Option<&ProjectNavigationProjection>,
        Ref<PageReady>,
    )>,
    mut commands: Commands,
) {
    let mut projection = None;
    for (entity, page, current, ready) in &views {
        if !page.url.starts_with("file://") && !page.url.starts_with("vmux://knowledge") {
            continue;
        }
        let rows = projection.get_or_insert_with(|| {
            focused
                .entity()
                .and_then(|space| spaces.get(space).ok())
                .map(|projects| projects.0.clone())
                .unwrap_or_default()
        });
        if !ready.is_added()
            && current.is_some_and(|current| current.0.as_slice() == rows.as_slice())
        {
            continue;
        }
        commands
            .entity(entity)
            .insert(ProjectNavigationProjection(rows.clone()));
        commands.trigger(UiStateWrite::<ProjectNavigation>::from_event(
            entity,
            &ProjectNavigation { rows: rows.clone() },
        ));
    }
}

#[derive(Component, Reflect, Default, Clone, Debug, PartialEq, Eq)]
#[reflect(Component)]
#[type_path = "vmux_desktop::space::project"]
#[require(Save)]
pub struct ExpandedProjectDirs(pub(super) Vec<String>);

const UNLISTED_DIRS: &[&str] = &[
    ".git",
    "DerivedData",
    "Pods",
    "__pycache__",
    "build",
    "dist",
    "node_modules",
    "target",
    "vendor",
    "venv",
];

pub(super) struct ProjectOutline<'a>(pub(super) &'a [String], pub(super) Vec<ProjectRow>);

impl From<ProjectOutline<'_>> for Vec<ProjectRow> {
    fn from(ProjectOutline(expanded, listed): ProjectOutline<'_>) -> Self {
        let mut rows = Vec::new();
        for mut project in listed {
            let is_collapsed = expanded
                .iter()
                .any(|held| held.strip_prefix('!') == Some(project.path.as_str()));
            let holds_root = expanded.iter().any(|held| held == project.path.as_str());
            let open = !project.missing && ((project.is_active && !is_collapsed) || holds_root);
            project.expanded = open;
            let mut stack = vec![project];
            while let Some(current) = stack.pop() {
                let descend = current.expanded;
                let dir_path = current.path.clone();
                let next_depth = current.depth + 1;
                rows.push(current);
                if !descend {
                    continue;
                }
                let mut children = Vec::new();
                for (name, entry_path, is_dir) in DirEntries::from(Path::new(&dir_path)).0 {
                    if UNLISTED_DIRS.contains(&name.as_str()) {
                        continue;
                    }
                    let path = entry_path.to_string_lossy().into_owned();
                    let holds = expanded.iter().any(|held| held == path.as_str());
                    children.push(ProjectRow {
                        label: name,
                        identity: String::new(),
                        display_path: path.clone(),
                        depth: next_depth,
                        kind: if is_dir {
                            ProjectRowKind::Directory
                        } else {
                            ProjectRowKind::File
                        },
                        expanded: is_dir && holds,
                        path,
                        is_active: false,
                        is_worktree: false,
                        missing: false,
                        branch: String::new(),
                    });
                }
                children.sort_by(|a, b| {
                    let b_opens =
                        matches!(b.kind, ProjectRowKind::Project | ProjectRowKind::Directory);
                    let a_opens =
                        matches!(a.kind, ProjectRowKind::Project | ProjectRowKind::Directory);
                    b_opens
                        .cmp(&a_opens)
                        .then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
                });
                for child in children.into_iter().rev() {
                    stack.push(child);
                }
            }
        }
        rows
    }
}
