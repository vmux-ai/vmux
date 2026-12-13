use bevy_reflect::prelude::*;
use std::ffi::OsStr;
use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use moonshine_save::prelude::Save;
use vmux_command::{CommandBarProjectRoots, WriteCommandBarSnapshots};
use vmux_ecs::event::{ProjectNavigation, ProjectRow, ProjectRowKind, ProjectTreeToggle};
use vmux_ecs::page::PageReady;
use vmux_ecs::{PageMetadata, UiStateWrite};
use vmux_git::state::{GitProjects, GitUiState};
use vmux_git::{GIT_PAGE_URL, GitPlugin};
use vmux_layout::space::SpaceOfPane;
use vmux_layout::window::WindowScope;

use super::SpaceProjects;
use super::discovery::ProjectScanSet;
use crate::driver::SpaceFsIo;

pub(super) struct ProjectOutlinePlugin;

impl Plugin for ProjectOutlinePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(tree_toggle).add_systems(
            Update,
            (
                publish_roots
                    .in_set(WriteCommandBarSnapshots)
                    .after(ProjectScanSet),
                publish_git_projects.after(ProjectScanSet),
                publish_navigation.after(ProjectScanSet),
            ),
        );
    }
}

fn tree_toggle(
    trigger: On<vmux_ecs::UiEvent<ProjectTreeToggle>>,
    space_of_pane: SpaceOfPane,
    scope: WindowScope,
    space_ids: Query<&vmux_layout::space::SpaceId>,
    settings: Option<Res<vmux_setting::AppSettings>>,
    mut expanded: Query<&mut ExpandedProjectDirs>,
    mut commands: Commands,
) {
    let Some(space) = space_of_pane.resolve(&trigger.event().payload.pane_id) else {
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
            settings
                .as_deref()
                .and_then(|s| vmux_setting::AppSettingsOps(s).space(&id.0))
        })
        .and_then(|space| space.active_dir())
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

fn publish_roots(projects: SpaceProjects, mut roots: Single<&mut CommandBarProjectRoots>) {
    let projected = projects.active_selector_rows();
    let mut next = Vec::new();
    let mut active = None;
    for project in &projected {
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
    projects: SpaceProjects,
    views: Query<(Entity, &PageMetadata, Option<&GitProjectsProjection>), With<PageReady>>,
    mut commands: Commands,
) {
    let mut projection = None;
    for (entity, page, current) in &views {
        if !page.url.starts_with(GIT_PAGE_URL) && page.url != GitPlugin::manifest().url {
            continue;
        }
        let rows = projection.get_or_insert_with(|| {
            GitProjectsProjection::from(projects.active_repository_rows().as_slice())
        });
        if current.is_some_and(|current| current.0.as_slice() == rows.0.as_slice()) {
            continue;
        }
        commands
            .entity(entity)
            .insert(GitProjectsProjection(rows.0.clone()));
        commands.trigger(UiStateWrite::<GitUiState>::from_event(
            entity,
            &GitProjects {
                rows: rows.0.clone(),
            },
        ));
    }
}

#[derive(Component, Default)]
struct ProjectNavigationProjection(Vec<ProjectRow>);

fn publish_navigation(
    projects: SpaceProjects,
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
        let rows = projection.get_or_insert_with(|| projects.active_selector_rows());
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

pub(super) struct ProjectOutline<'a>(pub(super) Option<&'a ExpandedProjectDirs>);

impl ProjectOutline<'_> {
    pub(super) fn expand_rows(&self, listed: Vec<ProjectRow>) -> Vec<ProjectRow> {
        let mut rows = Vec::new();
        for mut project in listed {
            let open = !project.missing
                && ((project.is_active && !self.is_collapsed(&project.path))
                    || self.holds(&project.path));
            project.expanded = open;
            let path = project.path.clone();
            let depth = project.depth;
            rows.push(project);
            if open {
                rows.extend(self.dir_children(Path::new(&path), depth + 1));
            }
        }
        rows
    }

    fn holds(&self, path: &str) -> bool {
        self.0
            .is_some_and(|dirs| dirs.0.iter().any(|held| held == path))
    }

    fn is_collapsed(&self, path: &str) -> bool {
        self.0.is_some_and(|dirs| {
            dirs.0
                .iter()
                .any(|held| held.strip_prefix('!') == Some(path))
        })
    }

    fn dir_children(&self, dir: &Path, depth: u32) -> Vec<ProjectRow> {
        let mut rows = Vec::new();
        for (name, entry_path, is_dir) in SpaceFsIo::read_dir_entries(dir) {
            if UNLISTED_DIRS.contains(&name.as_str()) {
                continue;
            }
            let path = entry_path.to_string_lossy().into_owned();
            rows.push(ProjectRow {
                label: name,
                identity: String::new(),
                display_path: path.clone(),
                depth,
                kind: match is_dir {
                    true => ProjectRowKind::Directory,
                    false => ProjectRowKind::File,
                },
                expanded: is_dir && self.holds(&path),
                path,
                is_active: false,
                is_worktree: false,
                missing: false,
                branch: String::new(),
            });
        }
        rows.sort_by(|a, b| {
            let b_opens = matches!(b.kind, ProjectRowKind::Project | ProjectRowKind::Directory);
            let a_opens = matches!(a.kind, ProjectRowKind::Project | ProjectRowKind::Directory);
            let folder_first = b_opens.cmp(&a_opens);
            folder_first.then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase()))
        });
        let mut out = Vec::new();
        for row in rows {
            let descend = row.expanded;
            let path = row.path.clone();
            out.push(row);
            if descend {
                out.extend(self.dir_children(Path::new(&path), depth + 1));
            }
        }
        out
    }
}
