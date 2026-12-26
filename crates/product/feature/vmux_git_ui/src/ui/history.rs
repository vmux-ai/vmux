#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::empty_state::EmptyState;
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use vmux_git::event::*;
use vmux_git::state::{GitCatalogProgress, GitOperationEligibility};

use super::operation::HeaderOperationButton;

const HISTORY_ROW_HEIGHT: f64 = 36.0;

#[component]
pub(super) fn HistoryCard(
    repository: GitRepositorySnapshot,
    selected_commit: String,
    operations: GitOperationEligibility,
    progress: GitCatalogProgress,
) -> Element {
    let commits = repository.commits;
    let commit_count = commits.len();
    let commits_empty = commits.is_empty();
    let selected_index = commits
        .iter()
        .position(|entry| entry.sha == selected_commit);
    let selected = selected_index.map(|index| commits[index].sha.clone());
    let pinned_indices = selected_index.into_iter().collect::<Vec<_>>();
    let empty = (!progress.loading && !progress.failed).then(|| {
        rsx! {
            EmptyState {
                icon: Some(LineIcon::GitCommit),
                title: translate("git-no-commits"),
                class: "h-full min-h-32 py-6".to_string(),
            }
        }
    });
    let footer = progress.failed.then(|| {
        rsx! {
            CatalogRetryFooter { catalog: GitCatalog::Commits }
        }
    });

    rsx! {
        section { class: "flex h-full min-h-0 flex-col",
            div { class: "flex h-10 shrink-0 items-center justify-end px-3",
                if let Some(commit) = selected {
                    CommitOperationsBar {
                        repo_root: repository.repo_root.clone(),
                        commit,
                        operations,
                    }
                }
            }
            VirtualList {
                id: "git-commits-list".to_string(),
                role: "list".to_string(),
                item_role: "listitem".to_string(),
                class: "min-h-0 flex-1 max-h-none! px-2 py-1.5".to_string(),
                item_count: commit_count,
                item_height: HISTORY_ROW_HEIGHT,
                viewport_height: 640.0,
                overscan: 6,
                pinned_indices,
                has_more: progress.has_more && !progress.failed,
                loading_more: progress.loading,
                skeleton_tail_count: if commits_empty { 4 } else { 3 },
                on_load_more: move |_| {
                    let _ = send(&GitCatalogNextRequest {
                        catalog: GitCatalog::Commits,
                    });
                },
                empty,
                footer,
                render_row: move |vrow: VirtualListRow| {
                    let Some(commit) = commits.get(vrow.index) else {
                        return rsx! {};
                    };
                    let selected = selected_commit == commit.sha;
                    let sha = commit.sha.clone();
                    let row_id = format!("git-commit-row-{}", vrow.index);
                    rsx! {
                        Button {
                            id: "{row_id}",
                            variant: ButtonVariant::Ghost,
                            title: "{commit.summary} — {commit.author} — {commit.date}",
                            class: if selected {
                                "h-9 w-full justify-start gap-2 rounded-md bg-foreground/[0.075] px-2.5 py-0 text-left text-foreground"
                            } else {
                                "h-9 w-full justify-start gap-2 rounded-md px-2.5 py-0 text-left text-foreground hover:bg-foreground/[0.04]"
                            },
                            onclick: move |_| {
                                let _ = send(&GitCommitSelectRequest {
                                    commit: sha.clone(),
                                });
                            },
                            LineIconView { icon: LineIcon::GitCommit, class: "h-3 w-3 shrink-0 text-git-reference/70" }
                            code { class: "shrink-0 font-mono text-[9px] text-git-reference", "{commit.short_sha}" }
                            span { class: "min-w-0 flex-1 truncate text-xs font-medium", "{commit.summary}" }
                            span { class: "shrink-0 text-[10px] text-muted-foreground", "{commit.date}" }
                        }
                    }
                },
            }
        }
    }
}

#[component]
fn CatalogRetryFooter(catalog: GitCatalog) -> Element {
    rsx! {
        div { class: "flex items-center justify-center px-2.5 py-2",
            Button {
                variant: ButtonVariant::Ghost,
                size: ButtonSize::Xs,
                class: "w-full gap-1.5 text-destructive hover:bg-destructive/10 hover:text-destructive".to_string(),
                onclick: move |_| {
                    let _ = send(&GitCatalogRetryRequest { catalog });
                },
                LineIconView { icon: LineIcon::RotateCcw, class: "h-3 w-3" }
                {translate("common-retry")}
            }
        }
    }
}

#[component]
fn CommitOperationsBar(
    repo_root: String,
    commit: String,
    operations: GitOperationEligibility,
) -> Element {
    rsx! {
        div { class: "flex shrink-0 items-center gap-0.5",
            HeaderOperationButton {
                icon: LineIcon::Check,
                shortcut: "space",
                label: translate("git-checkout-commit"),
                disabled: !operations.checkout_commit,
                danger: false,
                onpress: {
                    let repo_root = repo_root.clone();
                    let commit = commit.clone();
                    move |_| {
                        let _ = send(&GitCheckoutCommitRequest {
                            repo_root: repo_root.clone(),
                            commit: commit.clone(),
                        });
                    }
                },
            }
            HeaderOperationButton {
                icon: LineIcon::GitCommit,
                shortcut: "C",
                label: translate("git-cherry-pick"),
                disabled: !operations.cherry_pick,
                danger: false,
                onpress: {
                    let repo_root = repo_root.clone();
                    let commit = commit.clone();
                    move |_| {
                        let _ = send(&GitCherryPickRequest {
                            repo_root: repo_root.clone(),
                            commit: commit.clone(),
                        });
                    }
                },
            }
            HeaderOperationButton {
                icon: LineIcon::RotateCcw,
                shortcut: "t",
                label: translate("git-revert-commit"),
                disabled: !operations.revert_commit,
                danger: true,
                onpress: {
                    let repo_root = repo_root.clone();
                    let commit = commit.clone();
                    move |_| {
                        let _ = send(&GitRevertRequest {
                            repo_root: repo_root.clone(),
                            commit: commit.clone(),
                        });
                    }
                },
            }
        }
    }
}

#[component]
fn StashOperationsBar(
    repo_root: String,
    reference: String,
    operations: GitOperationEligibility,
) -> Element {
    rsx! {
        div { class: "flex shrink-0 items-center gap-0.5",
            HeaderOperationButton {
                icon: LineIcon::Package,
                shortcut: "g",
                label: translate("git-stash-pop"),
                disabled: !operations.stash_pop,
                danger: false,
                onpress: {
                    let repo_root = repo_root.clone();
                    let reference = reference.clone();
                    move |_| {
                        let _ = send(&GitStashPopRequest {
                            repo_root: repo_root.clone(),
                            reference: reference.clone(),
                        });
                    }
                },
            }
            HeaderOperationButton {
                icon: LineIcon::Trash,
                shortcut: "d",
                label: translate("git-stash-drop"),
                disabled: !operations.stash_drop,
                danger: true,
                onpress: {
                    let repo_root = repo_root.clone();
                    let reference = reference.clone();
                    move |_| {
                        let _ = send(&GitStashDropRequest {
                            repo_root: repo_root.clone(),
                            reference: reference.clone(),
                        });
                    }
                },
            }
        }
    }
}

#[component]
pub(super) fn StashCard(
    repository: GitRepositorySnapshot,
    selected_stash: String,
    operations: GitOperationEligibility,
    progress: GitCatalogProgress,
) -> Element {
    let stashes = repository.stashes;
    let stash_count = stashes.len();
    let stashes_empty = stashes.is_empty();
    let selected_index = stashes
        .iter()
        .position(|entry| entry.reference == selected_stash);
    let selected_ref = selected_index.map(|index| stashes[index].reference.clone());
    let pinned_indices = selected_index.into_iter().collect::<Vec<_>>();
    let footer = progress.failed.then(|| {
        rsx! {
            CatalogRetryFooter { catalog: GitCatalog::Stashes }
        }
    });

    rsx! {
        section { class: "flex h-full min-h-0 flex-col",
            div { class: "flex h-10 shrink-0 items-center justify-end px-3",
                if let Some(reference) = selected_ref {
                    StashOperationsBar {
                        repo_root: repository.repo_root.clone(),
                        reference,
                        operations,
                    }
                }
            }
            if !stashes_empty || progress.loading || progress.failed {
                VirtualList {
                    id: "git-stashes-list".to_string(),
                    role: "list".to_string(),
                    item_role: "listitem".to_string(),
                    class: "min-h-0 flex-1 max-h-none! px-2 py-1.5".to_string(),
                    item_count: stash_count,
                    item_height: HISTORY_ROW_HEIGHT,
                    viewport_height: 640.0,
                    overscan: 6,
                    pinned_indices,
                    has_more: progress.has_more && !progress.failed,
                    loading_more: progress.loading,
                    skeleton_tail_count: if stashes_empty { 4 } else { 3 },
                    on_load_more: move |_| {
                        let _ = send(&GitCatalogNextRequest {
                            catalog: GitCatalog::Stashes,
                        });
                    },
                    footer,
                    render_row: move |vrow: VirtualListRow| {
                        let Some(stash) = stashes.get(vrow.index) else {
                            return rsx! {};
                        };
                        let selected = selected_stash == stash.reference;
                        let reference = stash.reference.clone();
                        let row_id = format!("git-stash-row-{}", vrow.index);
                        rsx! {
                            Button {
                                id: "{row_id}",
                                variant: ButtonVariant::Ghost,
                                title: "{stash.message}",
                                class: if selected {
                                    "h-9 w-full justify-start gap-2 rounded-md bg-foreground/[0.075] px-2.5 py-0 text-left text-foreground"
                                } else {
                                    "h-9 w-full justify-start gap-2 rounded-md px-2.5 py-0 text-left text-foreground hover:bg-foreground/[0.04]"
                                },
                                onclick: move |_| {
                                    let _ = send(&GitStashSelectRequest {
                                        reference: reference.clone(),
                                    });
                                },
                                span { class: "shrink-0 rounded bg-rose-400/[0.08] px-1 font-mono text-[8px] text-rose-400", "{stash.index}" }
                                span { class: "min-w-0 flex-1 truncate text-xs font-medium", "{stash.message}" }
                                code { class: "shrink-0 font-mono text-[8px] text-muted-foreground", "{stash.reference}" }
                            }
                        }
                    },
                }
            }
        }
    }
}
