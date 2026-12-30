use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::relationship::Relationship;
use ron::ser;
use vmux_api::PageIcon;
use vmux_api::bookmark::{
    BookmarkFolderChoice, BookmarkFolderRow, BookmarkNode, BookmarkRow, BookmarkStateEvent,
    SmartBookmarkFolder,
};
use vmux_contract::team::Agent;
use vmux_contract::{Bookmark, BookmarkOrder, Folder, Pin};
use vmux_ecs::{Collapsed, PageIdentity, PageMetadata, UiStateWrite, Uuid};
use vmux_git::DiffSource;

use crate::Loading;
use crate::cef::Browser;
use crate::event::{PaneNode, PaneTreeState, StackNode};
use crate::hosted_page::StackSurface;
use crate::pane::SideSheetCardCollapsed;
use crate::projection::{BookmarkProjection, LayoutUiProjectionSet, PaneTreeProjection};
use crate::side_sheet::SideSheetSectionsExpanded;
use crate::space::{Space, SpaceHierarchy};
use crate::stack::{FocusedStack, LayoutFocus, LiveStack};
use crate::state::LayoutUiState;
use crate::tab::Tab;

use super::{LayoutProjection, PagePresentation};

pub(super) struct TreeSourcePlugin;

impl Plugin for TreeSourcePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (push_panes, push_bookmarks).in_set(LayoutUiProjectionSet::Source),
        );
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct BookmarkFolders(Vec<BookmarkFolderChoice>);

impl From<&[BookmarkNode]> for BookmarkFolders {
    fn from(nodes: &[BookmarkNode]) -> Self {
        let folders: Vec<&BookmarkFolderRow> = nodes
            .iter()
            .filter_map(|node| match node {
                BookmarkNode::Folder(folder) => Some(folder),
                BookmarkNode::Entry(_) => None,
            })
            .collect();
        let mut output = Vec::new();
        let mut visited = HashSet::new();
        let mut stack: Vec<(&BookmarkFolderRow, String, Vec<String>)> = folders
            .iter()
            .copied()
            .filter(|folder| folder.parent.is_none())
            .rev()
            .map(|folder| (folder, String::new(), Vec::new()))
            .collect();
        while let Some((folder, parent_label, ancestors)) = stack.pop() {
            if !visited.insert(folder.uuid.clone()) {
                continue;
            }
            let label = if parent_label.is_empty() {
                folder.name.clone()
            } else {
                format!("{parent_label} / {}", folder.name)
            };
            output.push(BookmarkFolderChoice {
                uuid: folder.uuid.clone(),
                label: label.clone(),
                ancestors: ancestors.clone(),
            });
            let mut child_ancestors = ancestors;
            child_ancestors.push(folder.uuid.clone());
            for child in folders
                .iter()
                .copied()
                .filter(|candidate| candidate.parent.as_deref() == Some(folder.uuid.as_str()))
                .rev()
            {
                stack.push((child, label.clone(), child_ancestors.clone()));
            }
        }
        Self(output)
    }
}

#[derive(QueryData)]
struct FolderRowData {
    uuid: &'static Uuid,
    name: &'static Name,
    children: Option<&'static Children>,
    collapsed: Has<Collapsed>,
    smart: Option<&'static SmartBookmarkFolder>,
    order: &'static BookmarkOrder,
    parent: Option<&'static ChildOf>,
}

#[derive(QueryData)]
struct BookmarkEntryData {
    parent: Option<&'static ChildOf>,
    uuid: &'static Uuid,
    metadata: &'static PageMetadata,
    order: &'static BookmarkOrder,
    pinned: Has<Pin>,
}

#[derive(QueryData)]
struct PaneNodeData {
    is_tab: Has<Tab>,
    is_space: Has<Space>,
    collapsed: Has<SideSheetCardCollapsed>,
    sections: Option<&'static SideSheetSectionsExpanded>,
    children: Option<&'static Children>,
}

#[derive(QueryData)]
struct PaneBrowserData {
    metadata: &'static PageMetadata,
    loading: Has<Loading>,
    identity: Option<&'static PageIdentity>,
    diff: Option<&'static DiffSource>,
    agent: Has<Agent>,
}

impl
    From<(
        Entity,
        bool,
        Option<&PageMetadata>,
        Option<(Entity, PaneBrowserDataItem<'_, '_>)>,
    )> for StackNode
{
    fn from(
        (stack, active, pending, browser_entry): (
            Entity,
            bool,
            Option<&PageMetadata>,
            Option<(Entity, PaneBrowserDataItem<'_, '_>)>,
        ),
    ) -> Self {
        if let Some((browser, row)) = browser_entry {
            let presentation =
                PagePresentation::try_from((pending, Some(row.metadata), row.identity))
                    .unwrap_or_else(|()| PagePresentation::from((row.metadata, row.identity)));
            let projected = presentation.metadata;
            let same_page = projected.url == row.metadata.url;
            return Self {
                id: stack.to_bits(),
                agent_id: (row.agent && same_page).then(|| browser.to_bits().to_string()),
                title: presentation.title,
                url: projected.url.clone(),
                icon: projected.icon.clone(),
                is_active: active,
                is_loading: row.loading || !same_page,
                is_dirty: same_page && row.diff.is_some_and(|source| source.dirty),
                bg_color: projected.bg_color.clone(),
            };
        }
        match pending {
            Some(metadata) => Self {
                id: stack.to_bits(),
                agent_id: None,
                title: metadata.title.clone(),
                url: metadata.url.clone(),
                icon: metadata.icon.clone(),
                is_active: active,
                is_loading: active,
                is_dirty: false,
                bg_color: metadata.bg_color.clone(),
            },
            None => Self {
                id: stack.to_bits(),
                agent_id: None,
                title: "New Stack".to_string(),
                url: String::new(),
                icon: PageIcon::None,
                is_active: active,
                is_loading: false,
                is_dirty: false,
                bg_color: None,
            },
        }
    }
}

fn push_panes(
    mut projection: LayoutProjection<PaneTreeState>,
    focus: FocusedStack,
    layout: LayoutFocus,
    spaces: SpaceHierarchy,
    surfaces: StackSurface,
    nodes: Query<PaneNodeData>,
    stacks: Query<Option<&PageMetadata>, LiveStack>,
    browsers: Query<PaneBrowserData, With<Browser>>,
) {
    let Some(target) = projection.target() else {
        return;
    };
    let Some(tab) = focus.tab else {
        return;
    };
    if !nodes.get(tab).is_ok_and(|node| node.is_tab) {
        return;
    }
    let sections = spaces
        .get(tab)
        .and_then(|space| nodes.get(space).ok())
        .filter(|node| node.is_space)
        .and_then(|node| node.sections)
        .copied()
        .unwrap_or_default();
    let mut panes = Vec::new();
    for pane in layout.leaves(tab) {
        let mut pane_stacks = Vec::new();
        let active_stack = layout.stack(pane);
        if let Ok(pane_node) = nodes.get(pane)
            && let Some(children) = pane_node.children
        {
            for stack in children.iter() {
                let Ok(stack_meta) = stacks.get(stack) else {
                    continue;
                };
                let pending = stack_meta.filter(|metadata| !metadata.url.is_empty());
                let browser_entry = surfaces.current(stack).and_then(|browser| {
                    let is_child = nodes
                        .get(stack)
                        .ok()
                        .and_then(|node| node.children)
                        .is_some_and(|children| children.contains(&browser));
                    is_child
                        .then(|| browsers.get(browser).ok().map(|row| (browser, row)))
                        .flatten()
                });
                pane_stacks.push(StackNode::from((
                    stack,
                    active_stack == Some(stack),
                    pending,
                    browser_entry,
                )));
            }
        }
        panes.push(PaneNode {
            id: pane.to_bits(),
            is_active: focus.pane == Some(pane),
            collapsed: nodes.get(pane).is_ok_and(|node| node.collapsed),
            bookmarks_expanded: sections.bookmarks,
            stacks: pane_stacks,
        });
    }
    let payload = PaneTreeState { panes };
    let body = ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .entity(target.entity)
        .insert(PaneTreeProjection(payload.clone()));
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(
            target.entity,
            &payload,
        ));
}

fn push_bookmarks(
    mut projection: LayoutProjection<BookmarkStateEvent>,
    pins: Query<(&Uuid, &PageMetadata, &BookmarkOrder, Has<Bookmark>), With<Pin>>,
    folders: Query<FolderRowData, With<Folder>>,
    bookmarks: Query<BookmarkEntryData, With<Bookmark>>,
) {
    let Some(target) = projection.target() else {
        return;
    };
    let mut pin_entries = Vec::new();
    for (uuid, metadata, order, bookmarked) in &pins {
        pin_entries.push((
            order.0,
            BookmarkRow {
                uuid: uuid.0.clone(),
                metadata: metadata.clone(),
                bookmarked,
                pinned: true,
            },
        ));
    }
    pin_entries.sort_by_key(|(order, _)| *order);
    let pin_rows = pin_entries.into_iter().map(|(_, row)| row).collect();
    let mut roots = Vec::new();
    for folder in &folders {
        if folder.smart.is_some() {
            continue;
        }
        let mut entries = Vec::new();
        if let Some(children) = folder.children {
            for child in children.iter() {
                if let Ok(entry) = bookmarks.get(child) {
                    entries.push((
                        entry.order.0,
                        BookmarkRow {
                            uuid: entry.uuid.0.clone(),
                            metadata: entry.metadata.clone(),
                            bookmarked: true,
                            pinned: entry.pinned,
                        },
                    ));
                }
            }
        }
        entries.sort_by_key(|(order, _)| *order);
        let kids = entries.into_iter().map(|(_, row)| row).collect();
        let parent = folder
            .parent
            .and_then(|parent| folders.get(parent.get()).ok().map(|row| row.uuid.0.clone()));
        roots.push((
            folder.order.0,
            BookmarkNode::Folder(BookmarkFolderRow {
                uuid: folder.uuid.0.clone(),
                name: folder.name.as_str().to_string(),
                collapsed: folder.collapsed,
                parent,
                children: kids,
            }),
        ));
    }
    for entry in &bookmarks {
        if entry.parent.is_some() {
            continue;
        }
        roots.push((
            entry.order.0,
            BookmarkNode::Entry(BookmarkRow {
                uuid: entry.uuid.0.clone(),
                metadata: entry.metadata.clone(),
                bookmarked: true,
                pinned: entry.pinned,
            }),
        ));
    }
    roots.sort_by_key(|(order, _)| *order);
    let nodes: Vec<BookmarkNode> = roots.into_iter().map(|(_, node)| node).collect();
    let folder_choices = BookmarkFolders::from(nodes.as_slice()).0;
    let payload = BookmarkStateEvent {
        pins: pin_rows,
        roots: nodes,
        folders: folder_choices,
    };
    let body = ser::to_string(&payload).unwrap_or_default();
    if !projection.should_emit(target, body) {
        return;
    }
    projection
        .commands
        .entity(target.entity)
        .insert(BookmarkProjection(payload.clone()));
    projection
        .commands
        .trigger(UiStateWrite::<LayoutUiState>::from_event(
            target.entity,
            &payload,
        ));
}
