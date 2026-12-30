use std::collections::HashSet;

use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::system::SystemParam;
use vmux_api::bookmark::{
    BookmarkFolderChoice, BookmarkFolderRow, BookmarkNode, BookmarkRow, BookmarkStateEvent,
    SmartBookmarkFolder,
};
use vmux_contract::{Bookmark, BookmarkOrder, Folder, Pin};
use vmux_ecs::{Collapsed, PageMetadata, Uuid};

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

#[derive(SystemParam)]
pub(super) struct BookmarkRows<'w, 's> {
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

    pub(super) fn snapshot(&self) -> BookmarkStateEvent {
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
        let folders = BookmarkFolders::from(nodes.as_slice()).0;
        BookmarkStateEvent {
            pins: pin_rows,
            roots: nodes,
            folders,
        }
    }
}
