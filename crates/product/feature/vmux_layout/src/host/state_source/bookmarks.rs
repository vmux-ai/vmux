use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use vmux_api::bookmark::{
    BookmarkFolderChoice, BookmarkFolderRow, BookmarkNode, BookmarkRow, BookmarkStateEvent,
    SmartBookmarkFolder,
};
use vmux_contract::{Bookmark, BookmarkOrder, Folder, Pin};
use vmux_ecs::{Collapsed, PageMetadata, UiStateWrite, Uuid};

use crate::projection::{BookmarkProjection, LayoutUiProjectionSet};
use crate::state::LayoutUiState;

use super::LayoutProjection;

pub(super) struct BookmarksPlugin;

impl Plugin for BookmarksPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(PostUpdate, push.in_set(LayoutUiProjectionSet::Source));
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct BookmarkFolders(Vec<BookmarkFolderChoice>);

impl BookmarkFolders {
    fn from_nodes(nodes: &[BookmarkNode]) -> Self {
        let folders = nodes
            .iter()
            .filter_map(|node| match node {
                BookmarkNode::Folder(folder) => Some(folder.clone()),
                BookmarkNode::Entry(_) => None,
            })
            .collect::<Vec<_>>();
        let mut output = Vec::new();
        Self::collect(&folders, None, "", &[], &mut HashSet::new(), &mut output);
        Self(output)
    }

    fn collect(
        folders: &[BookmarkFolderRow],
        parent: Option<&str>,
        parent_label: &str,
        ancestors: &[String],
        visited: &mut HashSet<String>,
        output: &mut Vec<BookmarkFolderChoice>,
    ) {
        for folder in folders
            .iter()
            .filter(|folder| folder.parent.as_deref() == parent)
        {
            if !visited.insert(folder.uuid.clone()) {
                continue;
            }
            let label = match parent_label.is_empty() {
                true => folder.name.clone(),
                false => format!("{parent_label} / {}", folder.name),
            };
            output.push(BookmarkFolderChoice {
                uuid: folder.uuid.clone(),
                label: label.clone(),
                ancestors: ancestors.to_vec(),
            });
            let mut child_ancestors = ancestors.to_vec();
            child_ancestors.push(folder.uuid.clone());
            Self::collect(
                folders,
                Some(&folder.uuid),
                &label,
                &child_ancestors,
                visited,
                output,
            );
        }
    }
}

#[derive(SystemParam)]
struct BookmarkRows<'w, 's> {
    pins: Query<
        'w,
        's,
        (
            &'static Uuid,
            &'static PageMetadata,
            &'static BookmarkOrder,
            Has<Bookmark>,
        ),
        With<Pin>,
    >,
    folders: Query<
        'w,
        's,
        (
            Entity,
            &'static Uuid,
            &'static Name,
            Option<&'static Children>,
            Has<Collapsed>,
            Option<&'static SmartBookmarkFolder>,
            &'static BookmarkOrder,
            Option<&'static ChildOf>,
        ),
        With<Folder>,
    >,
    roots: Query<
        'w,
        's,
        (
            &'static Uuid,
            &'static PageMetadata,
            &'static BookmarkOrder,
            Has<Pin>,
        ),
        (With<Bookmark>, Without<ChildOf>),
    >,
    bookmarks: Query<
        'w,
        's,
        (
            &'static Uuid,
            &'static PageMetadata,
            &'static BookmarkOrder,
            Has<Pin>,
        ),
        With<Bookmark>,
    >,
}

impl BookmarkRows<'_, '_> {
    fn row(uuid: &Uuid, metadata: &PageMetadata, bookmarked: bool, pinned: bool) -> BookmarkRow {
        BookmarkRow {
            uuid: uuid.0.clone(),
            metadata: metadata.clone(),
            bookmarked,
            pinned,
        }
    }

    fn snapshot(&self) -> BookmarkStateEvent {
        let mut pins = Vec::new();
        for (uuid, metadata, order, bookmarked) in &self.pins {
            pins.push((order.0, Self::row(uuid, metadata, bookmarked, true)));
        }
        pins.sort_by_key(|(order, _)| *order);
        let mut pin_rows = Vec::new();
        for (_, row) in pins {
            pin_rows.push(row);
        }
        let mut roots = Vec::new();
        for (_, uuid, name, children, collapsed, smart, order, parent) in &self.folders {
            if smart.is_some() {
                continue;
            }
            let mut entries = Vec::new();
            if let Some(children) = children {
                for child in children.iter() {
                    if let Ok((uuid, metadata, order, pinned)) = self.bookmarks.get(child) {
                        entries.push((order.0, Self::row(uuid, metadata, true, pinned)));
                    }
                }
            }
            entries.sort_by_key(|(order, _)| *order);
            let mut kids = Vec::new();
            for (_, row) in entries {
                kids.push(row);
            }
            let parent = parent.and_then(|parent| {
                self.folders
                    .get(parent.get())
                    .ok()
                    .map(|(_, uuid, _, _, _, _, _, _)| uuid.0.clone())
            });
            roots.push((
                order.0,
                BookmarkNode::Folder(BookmarkFolderRow {
                    uuid: uuid.0.clone(),
                    name: name.as_str().to_string(),
                    collapsed,
                    parent,
                    children: kids,
                }),
            ));
        }
        for (uuid, metadata, order, pinned) in &self.roots {
            roots.push((
                order.0,
                BookmarkNode::Entry(Self::row(uuid, metadata, true, pinned)),
            ));
        }
        roots.sort_by_key(|(order, _)| *order);
        let mut nodes = Vec::new();
        for (_, node) in roots {
            nodes.push(node);
        }
        let folders = BookmarkFolders::from_nodes(&nodes).0;
        BookmarkStateEvent {
            pins: pin_rows,
            roots: nodes,
            folders,
        }
    }
}

fn push(mut projection: LayoutProjection<BookmarkStateEvent>, rows: BookmarkRows) {
    let Some(target) = projection.target() else {
        return;
    };
    let payload = rows.snapshot();
    let body = ron::ser::to_string(&payload).unwrap_or_default();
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
