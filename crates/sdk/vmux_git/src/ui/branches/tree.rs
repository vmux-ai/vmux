#![allow(non_snake_case)]

use std::collections::{BTreeMap, HashSet};

use dioxus::prelude::*;
use vmux_ui::components::tree_row::{FileTreeRow, FileTreeRowGroup};
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::hooks::send;

use crate::event::{BranchFileEntry, BranchFileSelectRequest, BranchFilesNextRequest};

use super::super::model::{FileEntryPath, PathChangeBadge};

const BRANCH_TREE_ROW_HEIGHT: f64 = 28.0;

#[derive(Clone, PartialEq)]
enum FlatBranchRow {
    Directory {
        path: String,
        label: String,
        depth: u32,
        expanded: bool,
    },
    File {
        entry: BranchFileEntry,
        depth: u32,
    },
}

#[component]
pub(super) fn BranchFileTreeView(
    tree: BranchFileTree,
    files_ready: bool,
    files_loading: bool,
    files_has_more: bool,
    selected_path_bytes: Vec<u8>,
    active_path: Signal<String>,
    empty: Option<Element>,
    footer: Option<Element>,
    onfileselect: EventHandler<String>,
) -> Element {
    let mut collapsed = use_signal(HashSet::<String>::new);
    let mut revealed_path = use_signal(String::new);
    let mut scroll_target = use_signal(|| None::<usize>);
    let collapsed_snapshot = collapsed.read().clone();
    let flat_rows = tree.flatten(&collapsed_snapshot);
    let current_path = active_path();
    let selected_index = flat_rows.iter().position(|row| match row {
        FlatBranchRow::File { entry, .. } => {
            if current_path.is_empty() {
                selected_path_bytes == entry.path_bytes
            } else {
                current_path == entry.path
            }
        }
        FlatBranchRow::Directory { .. } => false,
    });
    let pinned_indices = selected_index.into_iter().collect::<Vec<_>>();
    let follow_tree = tree.clone();
    use_effect(move || {
        let path = active_path();
        if path.is_empty() {
            revealed_path.set(String::new());
            scroll_target.set(None);
            return;
        }
        if *revealed_path.peek() == path {
            return;
        }
        {
            let mut collapsed = collapsed.write();
            let mut parent = String::new();
            for segment in path
                .split('/')
                .take(path.split('/').count().saturating_sub(1))
            {
                if !parent.is_empty() {
                    parent.push('/');
                }
                parent.push_str(segment);
                collapsed.remove(&parent);
            }
        }
        let rows = follow_tree.flatten(&collapsed.peek());
        let index = rows
            .iter()
            .position(|row| matches!(row, FlatBranchRow::File { entry, .. } if entry.path == path));
        if let Some(index) = index {
            revealed_path.set(path);
            scroll_target.set(Some(index));
        }
    });
    let item_count = flat_rows.len();
    let list_class = if files_ready {
        "min-h-0 flex-1 max-h-none! px-2 pb-2"
    } else {
        "min-h-0 flex-1 max-h-none! pointer-events-none px-2 pb-2 opacity-45"
    };

    rsx! {
        VirtualList {
            id: "git-branch-files-list".to_string(),
            role: "tree".to_string(),
            item_role: "treeitem".to_string(),
            class: list_class.to_string(),
            item_count,
            item_height: BRANCH_TREE_ROW_HEIGHT,
            viewport_height: 640.0,
            overscan: 6,
            scroll_to_index: scroll_target(),
            scroll_align: VirtualScrollAlign::Nearest,
            pinned_indices,
            has_more: files_has_more,
            loading_more: files_loading,
            skeleton_tail_count: 4,
            on_load_more: move |_| {
                let _ = send(&BranchFilesNextRequest);
            },
            empty,
            footer,
            render_row: move |vrow: VirtualListRow| {
                let Some(row) = flat_rows.get(vrow.index) else {
                    return rsx! {};
                };
                match row {
                    FlatBranchRow::Directory {
                        path,
                        label,
                        depth,
                        expanded,
                    } => {
                        let toggle_path = path.clone();
                        rsx! {
                            FileTreeRowGroup {
                                FileTreeRow {
                                    path: path.clone(),
                                    label: label.clone(),
                                    is_dir: true,
                                    expanded: *expanded,
                                    show_dir_icon: true,
                                    depth: *depth,
                                    title: path.clone(),
                                    on_activate: move |_| {
                                        let mut collapsed = collapsed.write();
                                        if !collapsed.remove(&toggle_path) {
                                            collapsed.insert(toggle_path.clone());
                                        }
                                    },
                                }
                            }
                        }
                    }
                    FlatBranchRow::File { entry, depth } => rsx! {
                        BranchFileRow {
                            entry: entry.clone(),
                            depth: *depth,
                            selected_path_bytes: selected_path_bytes.clone(),
                            active_path,
                            onfileselect,
                        }
                    },
                }
            },
        }
    }
}

#[component]
fn BranchFileRow(
    entry: BranchFileEntry,
    depth: u32,
    selected_path_bytes: Vec<u8>,
    active_path: Signal<String>,
    onfileselect: EventHandler<String>,
) -> Element {
    let current_path = active_path();
    let selected = if current_path.is_empty() {
        selected_path_bytes == entry.path_bytes
    } else {
        current_path == entry.path
    };
    let path_bytes = entry.path_bytes.clone();
    let path = entry.path.clone();
    let status = PathChangeBadge::from(entry.change);
    let status_code = status.code;
    let status_class = status.class;
    rsx! {
        div { id: "{entry.row_id()}",
            FileTreeRowGroup {
                FileTreeRow {
                    path: entry.path.clone(),
                    label: FileEntryPath::from(entry.path.as_str()).name.to_string(),
                    is_dir: false,
                    active: selected,
                    depth,
                    title: entry.path.clone(),
                    trailing: rsx! {
                        span { class: "w-4 shrink-0 text-center font-mono text-[10px] font-semibold {status_class}", "{status_code}" }
                    },
                    on_activate: move |_| {
                        onfileselect.call(path.clone());
                        let _ = send(&BranchFileSelectRequest {
                            path_bytes: path_bytes.clone(),
                        });
                    },
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct BranchFileTree {
    roots: Vec<BranchFileNode>,
}

impl BranchFileTree {
    pub(super) fn from_files(files: Vec<BranchFileEntry>) -> Self {
        let mut root = BranchDirectoryBuilder::default();
        for file in files {
            root.insert(file);
        }
        Self {
            roots: root.finish(String::new()),
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    fn flatten(&self, collapsed: &HashSet<String>) -> Vec<FlatBranchRow> {
        let mut out = Vec::new();
        BranchFileNode::flatten(&self.roots, 0, collapsed, &mut out);
        out
    }
}

#[derive(Clone, PartialEq)]
enum BranchFileNode {
    Directory(BranchDirectoryNode),
    File(BranchFileEntry),
}

impl BranchFileNode {
    fn first_path_bytes(&self) -> &[u8] {
        match self {
            Self::Directory(directory) => &directory.first_path_bytes,
            Self::File(entry) => &entry.path_bytes,
        }
    }

    fn flatten(
        nodes: &[Self],
        depth: u32,
        collapsed: &HashSet<String>,
        out: &mut Vec<FlatBranchRow>,
    ) {
        for node in nodes {
            match node {
                Self::Directory(directory) => {
                    let expanded = !collapsed.contains(&directory.path);
                    out.push(FlatBranchRow::Directory {
                        path: directory.path.clone(),
                        label: directory.label.clone(),
                        depth,
                        expanded,
                    });
                    if expanded {
                        Self::flatten(&directory.children, depth + 1, collapsed, out);
                    }
                }
                Self::File(entry) => {
                    out.push(FlatBranchRow::File {
                        entry: entry.clone(),
                        depth,
                    });
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct BranchDirectoryNode {
    path: String,
    label: String,
    children: Vec<BranchFileNode>,
    first_path_bytes: Vec<u8>,
}

#[derive(Default)]
struct BranchDirectoryBuilder {
    directories: BTreeMap<String, BranchDirectoryBuilder>,
    files: Vec<BranchFileEntry>,
}

impl BranchDirectoryBuilder {
    fn insert(&mut self, file: BranchFileEntry) {
        let segments = file.path.split('/').collect::<Vec<_>>();
        let mut directory = self;
        for segment in segments.iter().take(segments.len().saturating_sub(1)) {
            directory = directory
                .directories
                .entry((*segment).to_string())
                .or_default();
        }
        directory.files.push(file);
    }

    fn finish(self, parent: String) -> Vec<BranchFileNode> {
        let mut nodes = Vec::with_capacity(self.directories.len() + self.files.len());
        for (name, directory) in self.directories {
            let path = if parent.is_empty() {
                name.clone()
            } else {
                format!("{parent}/{name}")
            };
            nodes.push(BranchFileNode::Directory(directory.node(path, name)));
        }
        nodes.extend(self.files.into_iter().map(BranchFileNode::File));
        nodes.sort_by(|left, right| left.first_path_bytes().cmp(right.first_path_bytes()));
        nodes
    }

    fn node(mut self, mut path: String, mut label: String) -> BranchDirectoryNode {
        while self.files.is_empty() && self.directories.len() == 1 {
            let Some((name, next)) = self.directories.pop_first() else {
                break;
            };
            path.push('/');
            path.push_str(&name);
            label.push('/');
            label.push_str(&name);
            self = next;
        }
        let children = self.finish(path.clone());
        let first_path_bytes = children
            .first()
            .map(BranchFileNode::first_path_bytes)
            .unwrap_or_default()
            .to_vec();
        BranchDirectoryNode {
            children,
            path,
            label,
            first_path_bytes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::PathChange;

    struct Fixture;

    impl Fixture {
        fn file(path: &str) -> BranchFileEntry {
            BranchFileEntry {
                path: path.to_string(),
                path_bytes: path.as_bytes().to_vec(),
                previous_path: None,
                previous_path_bytes: None,
                change: PathChange::Modified,
            }
        }

        fn paths(nodes: &[BranchFileNode], paths: &mut Vec<Vec<u8>>) {
            for node in nodes {
                match node {
                    BranchFileNode::Directory(directory) => {
                        Self::paths(&directory.children, paths);
                    }
                    BranchFileNode::File(file) => paths.push(file.path_bytes.clone()),
                }
            }
        }
    }

    #[test]
    fn file_tree_compacts_directories_and_follows_diff_path_order() {
        let tree = BranchFileTree::from_files(vec![
            Fixture::file("crates/app/vmux/src/main.rs"),
            Fixture::file("Cargo.toml"),
            Fixture::file(".github/workflows/ci.yml"),
            Fixture::file("crates/app/vmux/src/lib.rs"),
        ]);

        let BranchFileNode::Directory(workflows) = &tree.roots[0] else {
            panic!("first node must be the workflow directory");
        };
        assert_eq!(workflows.label, ".github/workflows");
        let BranchFileNode::File(root) = &tree.roots[1] else {
            panic!("second node must be the root file");
        };
        assert_eq!(FileEntryPath::from(root.path.as_str()).name, "Cargo.toml");
        let BranchFileNode::Directory(source) = &tree.roots[2] else {
            panic!("last node must be the source directory");
        };
        assert_eq!(source.label, "crates/app/vmux/src");
        assert_eq!(source.children.len(), 2);
        let BranchFileNode::File(first) = &source.children[0] else {
            panic!("source child must be a file");
        };
        assert_eq!(FileEntryPath::from(first.path.as_str()).name, "lib.rs");
        let mut paths = Vec::new();
        Fixture::paths(&tree.roots, &mut paths);
        assert_eq!(
            paths,
            [
                b".github/workflows/ci.yml".to_vec(),
                b"Cargo.toml".to_vec(),
                b"crates/app/vmux/src/lib.rs".to_vec(),
                b"crates/app/vmux/src/main.rs".to_vec(),
            ]
        );
    }
}
