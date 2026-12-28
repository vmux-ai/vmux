use std::collections::HashSet;
use vmux_flex::prelude::LayoutSystems;

use bevy_app::prelude::*;
use bevy_ecs::prelude::Changed;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::bookmark::{
    BookmarkFolderChoice, BookmarkFolderRow, BookmarkNode, BookmarkRow, BookmarkStateEvent,
};
use vmux_api::space::{ProjectRow, ProjectRowKind};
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
            vmux_contract::address::AddressProjectionSet
                .after(crate::presentation::PresentationFlushSet),
        )
        .configure_sets(
            PostUpdate,
            vmux_ecs::LayoutProjectionSet::SourceFlush
                .after(vmux_contract::address::AddressProjectionSet),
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
            bevy_ecs::schedule::ApplyDeferred.in_set(LayoutUiProjectionSet::SourceFlush),
        )
        .add_systems(
            PostUpdate,
            (
                project_bookmark_ui,
                project_remote.after(vmux_api::remote::RemoteProjectionSet),
            )
                .in_set(LayoutUiProjectionSet::Derive),
        )
        .add_systems(
            PostUpdate,
            bevy_ecs::schedule::ApplyDeferred.in_set(LayoutUiProjectionSet::DeriveFlush),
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
struct RemoteProjection(vmux_api::remote::UiRemote);

#[derive(Component, Clone, Debug, Default, PartialEq)]
struct BookmarkUiProjection(BookmarkUiState);

fn project_remote(
    source: Query<&vmux_api::remote::UiRemote>,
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

#[derive(serde::Serialize, serde::Deserialize)]
struct BookmarkUiBuilder {
    folders: Vec<BookmarkFolderRow>,
    choices: Vec<BookmarkFolderChoice>,
    rows: Vec<BookmarkTreeState>,
    visited: HashSet<String>,
}

impl BookmarkUiBuilder {
    fn build(bookmarks: &BookmarkStateEvent, active_page: Option<&StackNode>) -> BookmarkUiState {
        let active_route = active_page.and_then(|page| vmux_api::VmuxRoute::parse(&page.url));
        let mut pins = Vec::with_capacity(bookmarks.pins.len());
        for row in &bookmarks.pins {
            let active = active_route.as_ref().is_some_and(|active| {
                vmux_api::VmuxRoute::parse(&row.metadata.url)
                    .is_some_and(|pin| active.same_page(&pin))
            });
            pins.push(BookmarkPinState {
                row: row.clone(),
                active,
            });
        }

        let mut folders = Vec::new();
        for node in &bookmarks.roots {
            if let BookmarkNode::Folder(folder) = node {
                folders.push(folder.clone());
            }
        }
        let mut builder = Self {
            folders,
            choices: bookmarks.folders.clone(),
            rows: Vec::new(),
            visited: HashSet::new(),
        };
        for node in bookmarks.roots.clone() {
            match node {
                BookmarkNode::Folder(folder) if folder.parent.is_none() => {
                    builder.append_folder(folder, 0);
                }
                BookmarkNode::Entry(row) => builder.append_entry(row, None, 0),
                BookmarkNode::Folder(_) => {}
            }
        }

        BookmarkUiState {
            pins,
            rows: builder.rows,
            folders: bookmarks.folders.clone(),
            active_page: active_page.map(|page| PageMetadata {
                title: page.title.clone(),
                url: page.url.clone(),
                icon: page.icon.clone(),
                bg_color: page.bg_color.clone(),
            }),
        }
    }

    fn append_folder(&mut self, folder: BookmarkFolderRow, depth: u32) {
        if !self.visited.insert(folder.uuid.clone()) {
            return;
        }
        let mut child_folders = Vec::new();
        for candidate in &self.folders {
            if candidate.parent.as_deref() == Some(folder.uuid.as_str()) {
                child_folders.push(candidate.clone());
            }
        }
        let child_count = child_folders.len().saturating_add(folder.children.len()) as u32;
        let move_targets = self.folder_move_targets(&folder.uuid);
        self.rows
            .push(BookmarkTreeState::Folder(BookmarkFolderState {
                uuid: folder.uuid.clone(),
                name: folder.name.clone(),
                collapsed: folder.collapsed,
                depth,
                child_count,
                move_to_root: folder.parent.is_some(),
                move_targets,
            }));
        if folder.collapsed {
            return;
        }
        let child_depth = depth.saturating_add(1);
        for child in child_folders {
            self.append_folder(child, child_depth);
        }
        for row in folder.children {
            self.append_entry(row, Some(folder.uuid.clone()), child_depth);
        }
    }

    fn append_entry(&mut self, row: BookmarkRow, folder: Option<String>, depth: u32) {
        let move_targets = self.entry_move_targets(folder.as_deref());
        self.rows.push(BookmarkTreeState::Entry(BookmarkEntryState {
            row,
            depth,
            move_to_root: folder.is_some(),
            move_targets,
        }));
    }

    fn folder_move_targets(&self, uuid: &str) -> Vec<BookmarkFolderChoice> {
        let mut targets = Vec::new();
        for target in &self.choices {
            if target.uuid == uuid || target.ancestors.iter().any(|ancestor| ancestor == uuid) {
                continue;
            }
            targets.push(target.clone());
        }
        targets
    }

    fn entry_move_targets(&self, folder: Option<&str>) -> Vec<BookmarkFolderChoice> {
        let mut targets = Vec::new();
        for target in &self.choices {
            if Some(target.uuid.as_str()) == folder {
                continue;
            }
            targets.push(target.clone());
        }
        targets
    }
}

impl ActiveWorkspaceProject {
    pub(super) fn active(projects: &TabBoundaryState) -> Option<Self> {
        let index = projects
            .projects
            .iter()
            .position(|project| project.depth == 0 && project.is_active)?;
        let root = projects.projects[index].clone();
        let boundary = projects
            .boundary
            .as_ref()
            .filter(|boundary| boundary.effective_dir == root.path);
        Some(Self {
            children: Self::children(projects, index),
            choices: Self::choices(projects),
            project_dir: boundary.map(|b| b.project_dir.clone()).unwrap_or_default(),
            branch: boundary.map(|b| b.branch.clone()).unwrap_or_default(),
            branches: boundary
                .map(|_| projects.branches.clone())
                .unwrap_or_default(),
            root,
            expanded: false,
        })
    }

    pub(super) fn viewed(
        projects: &TabBoundaryState,
        path: &str,
        name: &str,
        branch: &str,
    ) -> Option<Self> {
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
        let mut choices = Self::choices(projects);
        if !choices.iter().any(|choice| choice.path == root.path) {
            choices.push(root.clone());
        }
        let branches = projects
            .boundary
            .as_ref()
            .filter(|boundary| boundary.effective_dir == path || boundary.project_dir == path)
            .map(|_| projects.branches.clone())
            .unwrap_or_default();
        Some(Self {
            children: index
                .map(|index| Self::children(projects, index))
                .unwrap_or_default(),
            root,
            choices,
            project_dir: path.to_string(),
            branch: branch.to_string(),
            branches,
            expanded: false,
        })
    }

    fn children(projects: &TabBoundaryState, index: usize) -> Vec<ProjectRow> {
        projects.projects[index + 1..]
            .iter()
            .take_while(|project| project.depth > 0)
            .cloned()
            .collect()
    }

    fn choices(projects: &TabBoundaryState) -> Vec<ProjectRow> {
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
        choices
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
        let next = BookmarkUiProjection(BookmarkUiBuilder::build(bookmarks, active_page));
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
