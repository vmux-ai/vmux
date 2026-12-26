#![allow(non_snake_case)]

use dioxus::core::{AttributeValue, Mutation, VirtualDom};
use dioxus::prelude::*;

use crate::ui::branches::BranchesCard;
use crate::ui::changes::ChangesCard;
use crate::ui::history::{HistoryCard, StashCard};
use vmux_git::event::{
    DiffKind, DiffLine, FileStatus, GitBranchFileEntry, GitCommitEntry, GitDiffRow,
    GitDiffViewport, GitFileEntry, GitPathChange, GitRepositorySnapshot, GitStashEntry, StyledSpan,
};
use vmux_git::state::{GitCatalogProgress, GitOperationEligibility};

use vmux_ui::git_diff::DiffView;

fn count_virtual_rows(mutations: &dioxus::core::Mutations) -> usize {
    mutations
        .edits
        .iter()
        .filter(|edit| {
            matches!(
                edit,
                Mutation::SetAttribute {
                    name: "data-vmux-virtual-index",
                    ..
                }
            )
        })
        .count()
}

fn has_attr(mutations: &dioxus::core::Mutations, attr: &str, expected: &str) -> bool {
    mutations.edits.iter().any(|edit| {
        matches!(
            edit,
            Mutation::SetAttribute {
                name,
                value: AttributeValue::Text(value),
                ..
            } if *name == attr && value == expected
        )
    })
}

fn empty_repo() -> GitRepositorySnapshot {
    GitRepositorySnapshot {
        path: "/repo".to_string(),
        repo_root: "/repo".to_string(),
        repo_name: "repo".to_string(),
        is_worktree: false,
        branch: "main".to_string(),
        base_ref: String::new(),
        upstream: String::new(),
        ahead: 0,
        behind: 0,
        files: Vec::new(),
        commits: Vec::new(),
        branches: Vec::new(),
        remote_branches: Vec::new(),
        tags: Vec::new(),
        stashes: Vec::new(),
    }
}

#[component]
fn HugeCommitHistory() -> Element {
    let mut repository = empty_repo();
    repository.commits = (0..10_500)
        .map(|index| {
            let sha = format!("{index:040x}");
            GitCommitEntry {
                short_sha: sha.get(..7).unwrap_or(&sha).to_string(),
                sha,
                author: "dev".to_string(),
                date: "1h".to_string(),
                summary: format!("commit message #{index}"),
                body: String::new(),
                references: String::new(),
            }
        })
        .collect();
    let selected_commit = repository.commits[9_999].sha.clone();
    rsx! {
        HistoryCard {
            repository,
            selected_commit,
            operations: GitOperationEligibility::default(),
            progress: GitCatalogProgress {
                initialized: true,
                loaded: true,
                loading: false,
                has_more: true,
                failed: false,
            },
        }
    }
}

#[test]
fn ten_thousand_commits_render_only_bounded_viewport_plus_pinned_row() {
    let mut dom = VirtualDom::new(HugeCommitHistory);
    let rendered = dom.rebuild_to_vec();
    let mounted_rows = count_virtual_rows(&rendered);

    assert!(has_attr(&rendered, "data-vmux-virtual-total", "10500"));
    assert!(
        mounted_rows <= 40,
        "expected O(viewport + overscan + pinned) rows, got {mounted_rows}"
    );
    assert!(has_attr(&rendered, "data-vmux-virtual-index", "9999"));
    assert!(has_attr(&rendered, "data-vmux-virtual-pinned", "true"));
}

#[component]
fn HugeChangesList() -> Element {
    let mut repository = empty_repo();
    repository.files = (0..5_000)
        .map(|index| {
            let path = format!("crates/pkg/src/file_{index}.rs");
            GitFileEntry {
                path_bytes: path.as_bytes().to_vec(),
                path,
                previous_path: None,
                previous_path_bytes: None,
                status: FileStatus::Modified,
                staged: index < 2_500,
                unstaged: index >= 2_500,
            }
        })
        .collect();
    let selected_path_bytes = repository.files[4_000].path_bytes.clone();
    rsx! {
        ChangesCard {
            repository,
            selected_path_bytes,
            confirm_discard: Vec::new(),
            commit_message: String::new(),
            commit_pending: String::new(),
            operations: GitOperationEligibility::default(),
        }
    }
}

#[test]
fn five_thousand_changed_files_render_bounded_virtual_rows_with_sticky_header() {
    let mut dom = VirtualDom::new(HugeChangesList);
    let rendered = dom.rebuild_to_vec();
    let mounted_rows = count_virtual_rows(&rendered);

    assert!(has_attr(&rendered, "data-vmux-virtual-total", "5002"));
    assert!(
        mounted_rows <= 45,
        "expected O(viewport + overscan + sticky + pinned) rows, got {mounted_rows}"
    );
    assert!(has_attr(&rendered, "data-vmux-virtual-sticky", "true"));
    assert!(has_attr(&rendered, "data-vmux-virtual-pinned", "true"));
}

#[component]
fn HugeBranchFilesList() -> Element {
    let files = (0..3_000)
        .map(|index| {
            let path = format!("src/mod_{}/file_{index}.rs", index / 50);
            GitBranchFileEntry {
                path_bytes: path.as_bytes().to_vec(),
                path,
                previous_path: None,
                previous_path_bytes: None,
                change: GitPathChange::Modified,
            }
        })
        .collect::<Vec<_>>();
    let active_path = use_signal(String::new);
    let file_query = use_signal(String::new);
    rsx! {
        BranchesCard {
            files,
            files_ready: true,
            files_total: 3_000,
            files_loading: false,
            files_has_more: false,
            files_error: String::new(),
            selected_path_bytes: Vec::new(),
            active_path,
            file_query,
            onfileselect: move |_| {},
        }
    }
}

#[test]
fn three_thousand_branch_files_render_bounded_virtual_tree_rows() {
    let mut dom = VirtualDom::new(HugeBranchFilesList);
    let rendered = dom.rebuild_to_vec();
    let mounted_rows = count_virtual_rows(&rendered);

    assert!(
        mounted_rows <= 50,
        "expected bounded branch tree rows, got {mounted_rows}"
    );
}

#[component]
fn HugeStashesList() -> Element {
    let mut repository = empty_repo();
    repository.stashes = (0..1_000)
        .map(|index| GitStashEntry {
            index: index as u32,
            reference: format!("stash@{{{index}}}"),
            message: format!("WIP stash {index}"),
        })
        .collect();
    rsx! {
        StashCard {
            repository,
            selected_stash: "stash@{750}".to_string(),
            operations: GitOperationEligibility::default(),
            progress: GitCatalogProgress {
                initialized: true,
                loaded: true,
                loading: false,
                has_more: false,
                failed: false,
            },
        }
    }
}

#[test]
fn one_thousand_stashes_render_bounded_virtual_rows_with_pinned_selection() {
    let mut dom = VirtualDom::new(HugeStashesList);
    let rendered = dom.rebuild_to_vec();
    let mounted_rows = count_virtual_rows(&rendered);

    assert!(has_attr(&rendered, "data-vmux-virtual-total", "1000"));
    assert!(
        mounted_rows <= 40,
        "expected bounded stash rows, got {mounted_rows}"
    );
    assert!(has_attr(&rendered, "data-vmux-virtual-index", "750"));
    assert!(has_attr(&rendered, "data-vmux-virtual-pinned", "true"));
}

#[component]
fn HugeMultiFileDiff() -> Element {
    let repo_root = use_signal(|| "/repo".to_string());
    let path = use_signal(String::new);
    let viewport = use_signal(|| {
        let mut lines = Vec::new();
        for file_idx in 0..50 {
            lines.push(DiffLine {
                kind: DiffKind::Hunk,
                old_no: None,
                new_no: None,
                hunk: None,
                spans: vec![StyledSpan {
                    text: format!("src/file_{file_idx}.rs"),
                    light_fg: [0; 3],
                    dark_fg: [0; 3],
                    bold: false,
                    italic: false,
                }],
            });
            for line_idx in 0..200 {
                lines.push(DiffLine {
                    kind: DiffKind::Add,
                    old_no: None,
                    new_no: Some(line_idx + 1),
                    hunk: None,
                    spans: vec![StyledSpan {
                        text: format!("let value_{file_idx}_{line_idx} = {line_idx};"),
                        light_fg: [0; 3],
                        dark_fg: [0; 3],
                        bold: false,
                        italic: false,
                    }],
                });
            }
        }
        let total = lines.len() as u32;
        Some(GitDiffViewport {
            generation: 1,
            revision: 1,
            first_line: 0,
            total_lines: total,
            has_more: false,
            lines,
            markers: Vec::new(),
            error: String::new(),
        })
    });
    let display_rows = use_signal(|| (0..10_050).map(GitDiffRow::Line).collect::<Vec<_>>());
    let rows_from = use_signal(|| Some(0));
    rsx! {
        DiffView {
            repo_root,
            path,
            viewport,
            display_rows,
            rows_from,
            identity: "multi-file-stress",
            loading: false,
            visible: true,
        }
    }
}

#[test]
fn multi_file_ten_thousand_line_diff_renders_only_bounded_rows_with_sticky_header() {
    let mut dom = VirtualDom::new(HugeMultiFileDiff);
    let rendered = dom.rebuild_to_vec();
    let mounted_rows = count_virtual_rows(&rendered);

    assert!(
        mounted_rows <= 100,
        "expected O(viewport + overscan) diff rows, got {mounted_rows}"
    );
    assert!(has_attr(&rendered, "data-vmux-virtual-sticky", "true"));
}
