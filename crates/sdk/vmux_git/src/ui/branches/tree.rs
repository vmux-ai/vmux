#![allow(non_snake_case)]

use std::collections::{BTreeMap, HashSet};

use dioxus::prelude::*;
use vmux_ui::components::tree_row::{FileTreeChildren, FileTreeRow, FileTreeRowGroup};
use vmux_ui::hooks::send;
use vmux_ui::scroll::ScrollIntoView;

use crate::event::{GitBranchFileEntry, GitBranchFileSelectRequest};

use super::super::model::PathChangeBadge;

#[component]
pub(super) fn BranchFileTreeView(
    tree: BranchFileTree,
    selected_path_bytes: Vec<u8>,
    active_path: Signal<String>,
    onfileselect: EventHandler<String>,
) -> Element {
    let mut collapsed = use_signal(HashSet::<String>::new);
    let mut revealed_path = use_signal(String::new);
    let follow_tree = tree.clone();
    use_effect(move || {
        let path = active_path();
        if path.is_empty() {
            revealed_path.set(String::new());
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
        let Some(row_id) = follow_tree.row_id(&path) else {
            return;
        };
        revealed_path.set(path.clone());
        spawn(async move {
            vmux_ui::platform::Platform::sleep(0).await;
            if *active_path.peek() != path {
                return;
            }
            ScrollIntoView::nearest_vertical(&row_id);
        });
    });
    rsx! {
        div { class: "flex min-w-0 flex-col",
            BranchFileTreeNodes {
                nodes: tree.roots,
                depth: 0,
                collapsed,
                selected_path_bytes,
                active_path,
                onfileselect,
            }
        }
    }
}

#[component]
fn BranchFileTreeNodes(
    nodes: Vec<BranchFileNode>,
    depth: u32,
    collapsed: Signal<HashSet<String>>,
    selected_path_bytes: Vec<u8>,
    active_path: Signal<String>,
    onfileselect: EventHandler<String>,
) -> Element {
    rsx! {
        for node in nodes {
            match node {
                BranchFileNode::Directory(directory) => {
                    let path = directory.path.clone();
                    let expanded = !collapsed.read().contains(&path);
                    rsx! {
                        div { key: "branch-dir-{path}",
                            FileTreeRowGroup {
                                FileTreeRow {
                                    path: directory.path.clone(),
                                    label: directory.label,
                                    is_dir: true,
                                    expanded,
                                    show_dir_icon: true,
                                    depth,
                                    title: directory.path.clone(),
                                    on_activate: move |_| {
                                        let mut collapsed = collapsed.write();
                                        if !collapsed.remove(&path) {
                                            collapsed.insert(path.clone());
                                        }
                                    },
                                }
                            }
                            FileTreeChildren { expanded,
                                BranchFileTreeNodes {
                                    nodes: directory.children,
                                    depth: depth + 1,
                                    collapsed,
                                    selected_path_bytes: selected_path_bytes.clone(),
                                    active_path,
                                    onfileselect,
                                }
                            }
                        }
                    }
                }
                BranchFileNode::File(entry) => rsx! {
                    BranchFileRow {
                        key: "branch-file-{entry.path_bytes:?}",
                        entry,
                        depth,
                        selected_path_bytes: selected_path_bytes.clone(),
                        active_path,
                        onfileselect,
                    }
                },
            }
        }
    }
}

#[component]
fn BranchFileRow(
    entry: GitBranchFileEntry,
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
                    label: entry.name().to_string(),
                    is_dir: false,
                    active: selected,
                    depth,
                    title: entry.path.clone(),
                    trailing: rsx! {
                        span { class: "w-4 shrink-0 text-center font-mono text-[10px] font-semibold {status_class}", "{status_code}" }
                    },
                    on_activate: move |_| {
                        onfileselect.call(path.clone());
                        let _ = send(&GitBranchFileSelectRequest {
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
    pub(super) fn from_files(files: Vec<GitBranchFileEntry>) -> Self {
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

    fn row_id(&self, path: &str) -> Option<String> {
        BranchFileNode::row_id(&self.roots, path)
    }
}

#[derive(Clone, PartialEq)]
enum BranchFileNode {
    Directory(BranchDirectoryNode),
    File(GitBranchFileEntry),
}

impl BranchFileNode {
    fn first_path_bytes(&self) -> &[u8] {
        match self {
            Self::Directory(directory) => &directory.first_path_bytes,
            Self::File(entry) => &entry.path_bytes,
        }
    }

    fn row_id(nodes: &[Self], path: &str) -> Option<String> {
        for node in nodes {
            match node {
                Self::Directory(directory) => {
                    if let Some(row_id) = Self::row_id(&directory.children, path) {
                        return Some(row_id);
                    }
                }
                Self::File(entry) if entry.path == path => return Some(entry.row_id()),
                Self::File(_) => {}
            }
        }
        None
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
    files: Vec<GitBranchFileEntry>,
}

impl BranchDirectoryBuilder {
    fn insert(&mut self, file: GitBranchFileEntry) {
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
    use crate::event::GitPathChange;

    struct Fixture;

    impl Fixture {
        fn file(path: &str) -> GitBranchFileEntry {
            GitBranchFileEntry {
                path: path.to_string(),
                path_bytes: path.as_bytes().to_vec(),
                previous_path: None,
                previous_path_bytes: None,
                change: GitPathChange::Modified,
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
        assert_eq!(root.name(), "Cargo.toml");
        let BranchFileNode::Directory(source) = &tree.roots[2] else {
            panic!("last node must be the source directory");
        };
        assert_eq!(source.label, "crates/app/vmux/src");
        assert_eq!(source.children.len(), 2);
        let BranchFileNode::File(first) = &source.children[0] else {
            panic!("source child must be a file");
        };
        assert_eq!(first.name(), "lib.rs");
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
