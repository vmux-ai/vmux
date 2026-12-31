use std::collections::HashSet;
use vmux_flex::prelude::LayoutSystems;

use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::bookmark::{BookmarkFolderRow, BookmarkNode, BookmarkRow, BookmarkStateEvent};
use vmux_api::remote::{RemoteProjectionSet, UiRemote};
use vmux_api::space::{ProjectRow, ProjectRowKind};
use vmux_api::{RouteMatch, RoutePattern, VmuxRoute};
use vmux_contract::address::AddressProjectionSet;
use vmux_contract::bookmark::BookmarkEditProjection;
use vmux_contract::layout::BrowserModalProjection;
pub use vmux_contract::layout::projection::{
    ExtensionLayoutProjection, ExtensionPopupProjection, ExtensionPopupSizeProjection,
    ProjectProjection, SpaceFormProjection, SpacesProjection,
};
use vmux_ecs::PageMetadata;

use crate::cef::LayoutCef;
use crate::event::{
    ActiveWorkspaceProject, BookmarkEntryState, BookmarkFolderState, BookmarkPinState,
    BookmarkTreeState, BookmarkUiState, PaneTreeState, StackNavigationState, StackNode,
    TabBoundaryState,
};
use crate::state::LayoutUiState;

use active_session::ActiveSessionPlugin;
use feedback::FeedbackProjectionPlugin;
use header::HeaderPlugin;
use side_sheet::{SideSheetPlugin, SideSheetProjection};
use tab_strip::TabStripPlugin;

mod active_session;
mod feedback;
mod header;
mod side_sheet;
mod tab_strip;
#[cfg(test)]
mod tests;

pub struct LayoutUiProjectionPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LayoutUiProjectionSet {
    Source,
    SourceFlush,
    Derive,
    DeriveFlush,
    Publish,
}

impl Plugin for LayoutUiProjectionPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            AddressProjectionSet.after(crate::presentation::PresentationFlushSet),
        )
        .configure_sets(
            PostUpdate,
            vmux_ecs::LayoutProjectionSet::SourceFlush.after(AddressProjectionSet),
        )
        .configure_sets(
            PostUpdate,
            (
                vmux_ecs::LayoutProjectionSet::Source,
                vmux_ecs::LayoutProjectionSet::SourceFlush,
                vmux_ecs::LayoutProjectionSet::Derive,
                vmux_ecs::LayoutProjectionSet::DeriveFlush,
                vmux_ecs::LayoutProjectionSet::Publish,
            )
                .chain()
                .after(crate::presentation::PresentationFlushSet)
                .before(LayoutSystems::Layout),
        )
        .configure_sets(
            PostUpdate,
            (
                LayoutUiProjectionSet::Source.in_set(vmux_ecs::LayoutProjectionSet::Source),
                LayoutUiProjectionSet::SourceFlush
                    .in_set(vmux_ecs::LayoutProjectionSet::SourceFlush),
                LayoutUiProjectionSet::Derive.in_set(vmux_ecs::LayoutProjectionSet::Derive),
                LayoutUiProjectionSet::DeriveFlush
                    .in_set(vmux_ecs::LayoutProjectionSet::DeriveFlush),
                LayoutUiProjectionSet::Publish.in_set(vmux_ecs::LayoutProjectionSet::Publish),
            ),
        )
        .add_plugins((
            ActiveSessionPlugin,
            FeedbackProjectionPlugin,
            HeaderPlugin,
            TabStripPlugin,
            SideSheetPlugin,
        ))
        .add_systems(
            PostUpdate,
            ApplyDeferred.in_set(LayoutUiProjectionSet::SourceFlush),
        )
        .add_systems(
            PostUpdate,
            (
                project_bookmark_ui,
                project_remote.after(RemoteProjectionSet),
            )
                .in_set(LayoutUiProjectionSet::Derive),
        )
        .add_systems(
            PostUpdate,
            ApplyDeferred.in_set(LayoutUiProjectionSet::DeriveFlush),
        )
        .add_systems(
            PostUpdate,
            (
                publish_bookmark_ui,
                publish_bookmark_edit,
                publish_remote,
                publish_space_projections,
                publish_extension_projections,
                publish_browser_modal,
            )
                .in_set(LayoutUiProjectionSet::Publish),
        );
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct PaneTreeProjection(pub PaneTreeState);

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct StackProjection(pub StackNavigationState);

#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct BookmarkProjection(pub BookmarkStateEvent);

#[derive(Component, Clone, Default, PartialEq)]
struct RemoteProjection(UiRemote);

#[derive(Component, Clone, Debug, Default, PartialEq)]
struct BookmarkUiProjection(BookmarkUiState);

fn project_remote(
    source: Query<&UiRemote>,
    layouts: Populated<(Entity, Option<&RemoteProjection>), With<LayoutCef>>,
    mut commands: Commands,
) {
    let value = source.single().cloned().unwrap_or_default();
    for (entity, previous) in &layouts {
        if previous.is_some_and(|previous| previous.0 == value) {
            continue;
        }
        commands
            .entity(entity)
            .insert(RemoteProjection(value.clone()));
    }
}

fn publish_remote(
    values: Populated<(Entity, &RemoteProjection), Changed<RemoteProjection>>,
    mut commands: Commands,
) {
    for (entity, value) in &values {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity, &value.0,
        ));
    }
}

fn publish_bookmark_edit(
    values: Populated<
        (Entity, &BookmarkEditProjection),
        (Changed<BookmarkEditProjection>, With<LayoutCef>),
    >,
    mut commands: Commands,
) {
    for (entity, value) in &values {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity, &value.0,
        ));
    }
}

fn publish_space_projections(
    projects: Query<(Entity, &ProjectProjection), (Changed<ProjectProjection>, With<LayoutCef>)>,
    spaces: Query<(Entity, &SpacesProjection), (Changed<SpacesProjection>, With<LayoutCef>)>,
    forms: Query<(Entity, &SpaceFormProjection), (Changed<SpaceFormProjection>, With<LayoutCef>)>,
    mut commands: Commands,
) {
    for (entity, value) in &projects {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity, &value.0,
        ));
    }
    for (entity, value) in &spaces {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity, &value.0,
        ));
    }
    for (entity, value) in &forms {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity, &value.0,
        ));
    }
}

fn publish_extension_projections(
    catalog: Query<
        (Entity, &ExtensionLayoutProjection),
        (Changed<ExtensionLayoutProjection>, With<LayoutCef>),
    >,
    popup: Query<
        (Entity, &ExtensionPopupProjection),
        (Changed<ExtensionPopupProjection>, With<LayoutCef>),
    >,
    popup_size: Query<
        (Entity, &ExtensionPopupSizeProjection),
        (Changed<ExtensionPopupSizeProjection>, With<LayoutCef>),
    >,
    mut commands: Commands,
) {
    for (entity, value) in &catalog {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity, &value.0,
        ));
    }
    for (entity, value) in &popup {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity, &value.0,
        ));
    }
    for (entity, value) in &popup_size {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity, &value.0,
        ));
    }
}

fn publish_browser_modal(
    modals: Query<
        (Entity, &BrowserModalProjection),
        (Changed<BrowserModalProjection>, With<LayoutCef>),
    >,
    mut commands: Commands,
) {
    for (entity, value) in &modals {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity, &value.0,
        ));
    }
}

impl From<(&BookmarkStateEvent, Option<&StackNode>)> for BookmarkUiProjection {
    fn from((bookmarks, active_page): (&BookmarkStateEvent, Option<&StackNode>)) -> Self {
        let active_route = active_page.and_then(|p| VmuxRoute::try_from(p.url.as_str()).ok());
        let pins = bookmarks
            .pins
            .iter()
            .map(|row| BookmarkPinState {
                row: row.clone(),
                active: active_route.as_ref().is_some_and(|active| {
                    let url = row.metadata.url.as_str();
                    let pat = RoutePattern::from((url, false));
                    VmuxRoute::try_from(url).is_ok()
                        && bool::from(RouteMatch(pat, active.as_ref().as_str()))
                }),
            })
            .collect();
        let all_folders: Vec<_> = bookmarks
            .roots
            .iter()
            .filter_map(|n| match n {
                BookmarkNode::Folder(folder) => Some(folder),
                BookmarkNode::Entry(_) => None,
            })
            .collect();
        let (mut rows, mut visited, mut stack) = (
            Vec::new(),
            HashSet::new(),
            Vec::<(Option<&str>, u32, Result<&BookmarkFolderRow, &BookmarkRow>)>::new(),
        );
        for node in bookmarks.roots.iter().rev() {
            match node {
                BookmarkNode::Folder(f) if f.parent.is_none() => stack.push((None, 0, Ok(f))),
                BookmarkNode::Entry(row) => stack.push((None, 0, Err(row))),
                BookmarkNode::Folder(_) => {}
            }
        }
        while let Some((parent, depth, item)) = stack.pop() {
            match item {
                Ok(folder) => {
                    if !visited.insert(folder.uuid.as_str()) {
                        continue;
                    }
                    let children: Vec<_> = all_folders
                        .iter()
                        .copied()
                        .filter(|c| c.parent.as_deref() == Some(folder.uuid.as_str()))
                        .collect();
                    let move_targets = bookmarks
                        .folders
                        .iter()
                        .filter(|t| t.uuid != folder.uuid && !t.ancestors.contains(&folder.uuid))
                        .cloned()
                        .collect();
                    rows.push(BookmarkTreeState::Folder(BookmarkFolderState {
                        uuid: folder.uuid.clone(),
                        name: folder.name.clone(),
                        collapsed: folder.collapsed,
                        depth,
                        child_count: children.len().saturating_add(folder.children.len()) as u32,
                        move_to_root: folder.parent.is_some(),
                        move_targets,
                    }));
                    if folder.collapsed {
                        continue;
                    }
                    let next = depth.saturating_add(1);
                    for row in folder.children.iter().rev() {
                        stack.push((Some(folder.uuid.as_str()), next, Err(row)));
                    }
                    for child in children.into_iter().rev() {
                        stack.push((Some(folder.uuid.as_str()), next, Ok(child)));
                    }
                }
                Err(row) => {
                    let move_targets = bookmarks
                        .folders
                        .iter()
                        .filter(|t| Some(t.uuid.as_str()) != parent)
                        .cloned()
                        .collect();
                    rows.push(BookmarkTreeState::Entry(BookmarkEntryState {
                        row: row.clone(),
                        depth,
                        move_to_root: parent.is_some(),
                        move_targets,
                    }));
                }
            }
        }
        Self(BookmarkUiState {
            pins,
            rows,
            folders: bookmarks.folders.clone(),
            active_page: active_page.map(|p| PageMetadata {
                title: p.title.clone(),
                url: p.url.clone(),
                icon: p.icon.clone(),
                bg_color: p.bg_color.clone(),
            }),
        })
    }
}

impl TryFrom<&TabBoundaryState> for ActiveWorkspaceProject {
    type Error = ();

    fn try_from(projects: &TabBoundaryState) -> Result<Self, Self::Error> {
        let index = projects
            .projects
            .iter()
            .position(|project| project.depth == 0 && project.is_active)
            .ok_or(())?;
        let root = projects.projects[index].clone();
        let boundary = projects
            .boundary
            .as_ref()
            .filter(|boundary| boundary.effective_dir == root.path);
        let children = projects.projects[index + 1..]
            .iter()
            .take_while(|project| project.depth > 0)
            .cloned()
            .collect();
        let mut choices: Vec<ProjectRow> = Vec::new();
        for project in &projects.projects {
            if project.depth != 0 || project.missing || project.kind != ProjectRowKind::Project {
                continue;
            }
            let existing = choices.iter_mut().find(|held| {
                if !held.identity.is_empty() && !project.identity.is_empty() {
                    return held.identity == project.identity;
                }
                held.display_path == project.display_path
            });
            if let Some(existing) = existing {
                if project.is_active && !existing.is_active {
                    existing.clone_from(project);
                    existing.is_worktree = false;
                }
                continue;
            }
            let mut projected = project.clone();
            projected.is_worktree = false;
            choices.push(projected);
        }
        Ok(Self {
            children,
            choices,
            project_dir: boundary.map(|b| b.project_dir.clone()).unwrap_or_default(),
            branch: boundary.map(|b| b.branch.clone()).unwrap_or_default(),
            branches: boundary
                .map(|_| projects.branches.clone())
                .unwrap_or_default(),
            root,
            expanded: false,
        })
    }
}

impl From<(&TabBoundaryState, &str, &str, &str)> for ActiveWorkspaceProject {
    fn from((projects, path, name, branch): (&TabBoundaryState, &str, &str, &str)) -> Self {
        let index = projects.projects.iter().position(|project| {
            project.depth == 0
                && project.kind == ProjectRowKind::Project
                && (project.path == path || project.display_path == path)
        });
        let root = index
            .map(|index| projects.projects[index].clone())
            .unwrap_or_else(|| ProjectRow {
                path: path.to_string(),
                label: name.to_string(),
                display_path: path.to_string(),
                is_active: true,
                branch: branch.to_string(),
                ..Default::default()
            });
        let mut choices: Vec<ProjectRow> = Vec::new();
        for project in &projects.projects {
            if project.depth != 0 || project.missing || project.kind != ProjectRowKind::Project {
                continue;
            }
            let existing = choices.iter_mut().find(|held| {
                if !held.identity.is_empty() && !project.identity.is_empty() {
                    return held.identity == project.identity;
                }
                held.display_path == project.display_path
            });
            if let Some(existing) = existing {
                if project.is_active && !existing.is_active {
                    existing.clone_from(project);
                    existing.is_worktree = false;
                }
                continue;
            }
            let mut projected = project.clone();
            projected.is_worktree = false;
            choices.push(projected);
        }
        if !choices.iter().any(|choice| choice.path == root.path) {
            choices.push(root.clone());
        }
        let branches = projects
            .boundary
            .as_ref()
            .filter(|boundary| boundary.effective_dir == path || boundary.project_dir == path)
            .map(|_| projects.branches.clone())
            .unwrap_or_default();
        let children = index
            .map(|index| {
                projects.projects[index + 1..]
                    .iter()
                    .take_while(|project| project.depth > 0)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        Self {
            children,
            root,
            choices,
            project_dir: path.to_string(),
            branch: branch.to_string(),
            branches,
            expanded: false,
        }
    }
}

fn project_bookmark_ui(
    layouts: Populated<
        (
            Entity,
            Option<&BookmarkProjection>,
            Option<&SideSheetProjection>,
            Option<&BookmarkUiProjection>,
        ),
        (
            With<LayoutCef>,
            Or<(
                Added<LayoutCef>,
                Changed<BookmarkProjection>,
                Changed<SideSheetProjection>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    let empty = BookmarkStateEvent::default();
    for (entity, bookmarks, side_sheet, current) in &layouts {
        let bookmarks = bookmarks.map(|projection| &projection.0).unwrap_or(&empty);
        let active_page = side_sheet.and_then(|projection| projection.state.active_page.as_ref());
        let next = BookmarkUiProjection::from((bookmarks, active_page));
        if current == Some(&next) {
            continue;
        }
        commands.entity(entity).insert(next);
    }
}

fn publish_bookmark_ui(
    projections: Populated<(Entity, &BookmarkUiProjection), Changed<BookmarkUiProjection>>,
    mut commands: Commands,
) {
    for (entity, projection) in &projections {
        commands.trigger(vmux_ecs::UiStateWrite::<LayoutUiState>::from_event(
            entity,
            &projection.0,
        ));
    }
}
