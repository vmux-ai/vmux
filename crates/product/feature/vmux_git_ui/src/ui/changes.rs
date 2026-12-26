#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonVariant};
use vmux_ui::components::empty_state::EmptyState;
use vmux_ui::components::textarea::{Textarea, TextareaVariant};
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow};
use vmux_ui::file_icon::TypeIcon;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::icon::{LineIcon, LineIconView};

use vmux_git::event::*;
use vmux_git::state::{GitOperationEligibility, GitPanel};

use super::model::FileStatusBadge;
use super::operation::HeaderOperationButton;

const SECTION_HEADER_HEIGHT: f64 = 32.0;
const FILE_ROW_COMPACT_HEIGHT: f64 = 40.0;
const FILE_ROW_SUBTITLE_HEIGHT: f64 = 44.0;

#[derive(Clone, PartialEq)]
enum ChangeListRow {
    Header {
        title: String,
        total: usize,
    },
    File {
        row_index: usize,
        entry: GitFileEntry,
        staged_view: bool,
    },
}

struct ChangeListModel {
    rows: Vec<ChangeListRow>,
    measured_heights: Vec<Option<f64>>,
    sticky_indices: Vec<usize>,
    pinned_indices: Vec<usize>,
    staged_count: u32,
    has_unstaged: bool,
}

impl From<(&[GitFileEntry], &[u8])> for ChangeListModel {
    fn from((files, selected_path_bytes): (&[GitFileEntry], &[u8])) -> Self {
        let mut staged = Vec::new();
        let mut unstaged = Vec::new();
        for (index, entry) in files.iter().enumerate() {
            if entry.staged {
                staged.push((index, entry.clone()));
            }
            if entry.unstaged {
                unstaged.push((index, entry.clone()));
            }
        }
        let staged_count = staged.len() as u32;
        let has_unstaged = !unstaged.is_empty();
        let mut rows = Vec::with_capacity(staged.len() + unstaged.len() + 2);
        let mut measured_heights = Vec::with_capacity(staged.len() + unstaged.len() + 2);
        let mut sticky_indices = Vec::new();
        let mut pinned_indices = Vec::new();

        for (title_key, staged_view, entries) in [
            ("git-staged-changes", true, staged),
            ("git-unstaged-changes", false, unstaged),
        ] {
            if entries.is_empty() {
                continue;
            }
            sticky_indices.push(rows.len());
            rows.push(ChangeListRow::Header {
                title: translate(title_key),
                total: entries.len(),
            });
            measured_heights.push(Some(SECTION_HEADER_HEIGHT));
            for (row_index, entry) in entries {
                if entry.path_bytes == selected_path_bytes && pinned_indices.is_empty() {
                    pinned_indices.push(rows.len());
                }
                let height = if entry.parent().is_empty() {
                    FILE_ROW_COMPACT_HEIGHT
                } else {
                    FILE_ROW_SUBTITLE_HEIGHT
                };
                rows.push(ChangeListRow::File {
                    row_index,
                    entry,
                    staged_view,
                });
                measured_heights.push(Some(height));
            }
        }
        Self {
            rows,
            measured_heights,
            sticky_indices,
            pinned_indices,
            staged_count,
            has_unstaged,
        }
    }
}

#[component]
pub(super) fn ChangesCard(
    repository: GitRepositorySnapshot,
    selected_path_bytes: Vec<u8>,
    confirm_discard: Vec<u8>,
    commit_message: String,
    commit_pending: String,
    operations: GitOperationEligibility,
) -> Element {
    let ChangeListModel {
        rows,
        measured_heights,
        sticky_indices,
        pinned_indices,
        staged_count,
        has_unstaged,
    } = ChangeListModel::from((repository.files.as_slice(), selected_path_bytes.as_slice()));
    let item_count = rows.len();
    let repo_root = repository.repo_root.clone();
    let files_empty = repository.files.is_empty();
    let empty = rsx! {
        EmptyState {
            icon: Some(LineIcon::ShieldCheck),
            title: translate("git-repository-clean"),
            class: "h-full min-h-16 py-4".to_string(),
        }
    };

    rsx! {
        section { class: "flex h-full min-h-0 flex-col",
            div { class: "flex h-10 shrink-0 items-center justify-end px-3",
                FileOperationsBar {
                    repo_root: repo_root.clone(),
                    has_unstaged,
                    operations: operations.clone(),
                }
            }
            VirtualList {
                id: "git-changes-list".to_string(),
                role: "list".to_string(),
                item_role: "listitem".to_string(),
                class: "min-h-0 flex-1 max-h-none! px-2 py-1.5".to_string(),
                item_count,
                item_height: FILE_ROW_COMPACT_HEIGHT,
                viewport_height: 640.0,
                overscan: 6,
                measured_heights,
                sticky_indices,
                pinned_indices,
                empty: Some(empty),
                render_row: move |vrow: VirtualListRow| {
                    let Some(item) = rows.get(vrow.index) else {
                        return rsx! {};
                    };
                    match item {
                        ChangeListRow::Header { title, total } => rsx! {
                            FileSectionHeader {
                                title: title.clone(),
                                total: *total,
                            }
                        },
                        ChangeListRow::File {
                            row_index,
                            entry,
                            staged_view,
                        } => rsx! {
                            FileRow {
                                row_index: *row_index,
                                entry: entry.clone(),
                                repo_root: repo_root.clone(),
                                staged_view: *staged_view,
                                selected_path_bytes: selected_path_bytes.clone(),
                                confirm_discard: confirm_discard.clone(),
                            }
                        },
                    }
                },
            }
            if !files_empty || !commit_pending.is_empty() {
                CommitPanel {
                    staged_count,
                    commit_message,
                    commit_pending,
                    can_commit: operations.commit,
                }
            }
        }
    }
}

#[component]
fn FileSectionHeader(title: String, total: usize) -> Element {
    rsx! {
        div { class: "flex h-8 items-center justify-between bg-card/85 px-2.5 text-[10px] font-semibold text-muted-foreground backdrop-blur-md",
            span { "{title}" }
            span { class: "tabular-nums", "{total}" }
        }
    }
}

#[component]
fn FileOperationsBar(
    repo_root: String,
    has_unstaged: bool,
    operations: GitOperationEligibility,
) -> Element {
    rsx! {
        div { class: "flex shrink-0 items-center gap-0.5",
            if has_unstaged {
                HeaderOperationButton {
                    icon: LineIcon::Plus,
                    shortcut: "",
                    label: translate("git-stage-all"),
                    disabled: !operations.stage_all,
                    danger: false,
                    onpress: {
                        let repo_root = repo_root.clone();
                        move |_| {
                            let _ = send(&GitStageAllRequest { path: repo_root.clone() });
                        }
                    },
                }
            }
            HeaderOperationButton {
                icon: LineIcon::Package,
                shortcut: "s",
                label: translate("git-stash"),
                disabled: !operations.stash,
                danger: false,
                onpress: {
                    let repo_root = repo_root.clone();
                    move |_| {
                        let _ = send(&GitStashPushRequest {
                            repo_root: repo_root.clone(),
                        });
                    }
                },
            }
            HeaderOperationButton {
                icon: LineIcon::Pencil,
                shortcut: "A",
                label: translate("git-amend"),
                disabled: !operations.amend,
                danger: false,
                onpress: {
                    let repo_root = repo_root.clone();
                    move |_| {
                        let _ = send(&GitAmendRequest {
                            repo_root: repo_root.clone(),
                        });
                    }
                },
            }
        }
    }
}

#[component]
fn FileRow(
    row_index: usize,
    entry: GitFileEntry,
    repo_root: String,
    staged_view: bool,
    selected_path_bytes: Vec<u8>,
    confirm_discard: Vec<u8>,
) -> Element {
    let absolute = entry.absolute_path(&repo_root);
    let selected = selected_path_bytes == entry.path_bytes;
    let file_path_bytes = entry.path_bytes.clone();
    let file_name = entry.name().to_string();
    let parent = entry.parent().to_string();
    let status = FileStatusBadge::from(entry.status);
    let status_label = status.label;
    let status_code = status.code;
    let status_class = status.class;
    let can_discard = entry.can_discard() && !staged_view;
    let confirming = confirm_discard == entry.path_bytes;
    let section = if staged_view { "staged" } else { "unstaged" };
    let row_id = format!("git-file-{section}-row-{row_index}");

    rsx! {
        div {
            id: "{row_id}",
            class: if selected {
                "group flex min-h-9 cursor-default items-center gap-2 rounded-md bg-primary/[0.10] px-2.5 text-foreground"
            } else {
                "group flex min-h-9 cursor-default items-center gap-2 rounded-md px-2.5 hover:bg-foreground/[0.045]"
            },
            onclick: {
                let file_path_bytes = file_path_bytes.clone();
                move |_| {
                    let _ = send(&GitFileSelectRequest {
                        path_bytes: file_path_bytes.clone(),
                    });
                }
            },
            span { class: "w-4 shrink-0 text-center font-mono text-xs font-semibold {status_class}", title: "{status_label}", "{status_code}" }
            TypeIcon { path: entry.path.clone(), is_dir: false, class: "h-4 w-4 shrink-0 opacity-80" }
            div { class: "min-w-0 flex-1",
                div { class: "truncate text-[13px]", "{file_name}" }
                if !parent.is_empty() {
                    div { class: "truncate text-[10px] text-muted-foreground", "{parent}" }
                }
            }
            div { class: "flex shrink-0 items-center gap-0.5 opacity-100 sm:opacity-0 sm:group-hover:opacity-100 sm:group-focus-within:opacity-100",
                Button {
                    variant: ButtonVariant::Ghost,
                    class: "h-7 w-7 p-0 text-muted-foreground hover:bg-foreground/[0.08] hover:text-foreground",
                    title: if staged_view { translate("git-unstage") } else { translate("git-stage") },
                    aria_label: if staged_view { translate("git-unstage") } else { translate("git-stage") },
                    onclick: {
                        let absolute = absolute.clone();
                        let path_bytes = file_path_bytes.clone();
                        let repo_root = repo_root.clone();
                        move |event: Event<MouseData>| {
                            event.stop_propagation();
                            let _ = send(&GitPanelSelectRequest { panel: GitPanel::Files });
                            if staged_view {
                                let _ = send(&GitUnstageRequest { repo_root: repo_root.clone(), path: absolute.clone(), path_bytes: path_bytes.clone() });
                            } else {
                                let _ = send(&GitStageRequest { repo_root: repo_root.clone(), path: absolute.clone(), path_bytes: path_bytes.clone() });
                            }
                        }
                    },
                    LineIconView { icon: if staged_view { LineIcon::Minus } else { LineIcon::Plus }, class: "h-3.5 w-3.5" }
                }
                if can_discard {
                    Button {
                        variant: ButtonVariant::Ghost,
                        class: if confirming {
                            "h-7 w-7 bg-destructive/15 p-0 text-destructive hover:bg-destructive/20 hover:text-destructive"
                        } else {
                            "h-7 w-7 p-0 text-muted-foreground hover:bg-destructive/10 hover:text-destructive"
                        },
                        title: if confirming { translate("git-confirm-discard") } else { translate("git-discard") },
                        aria_label: if confirming { translate("git-confirm-discard") } else { translate("git-discard") },
                        onclick: {
                            let path_bytes = file_path_bytes.clone();
                            move |event: Event<MouseData>| {
                                event.stop_propagation();
                                let _ = send(&GitDiscardFileRequest {
                                    path_bytes: path_bytes.clone(),
                                });
                            }
                        },
                        LineIconView { icon: if confirming { LineIcon::AlertCircle } else { LineIcon::RotateCcw }, class: "h-3.5 w-3.5" }
                    }
                }
            }
        }
    }
}

#[component]
fn CommitPanel(
    staged_count: u32,
    commit_message: String,
    commit_pending: String,
    can_commit: bool,
) -> Element {
    let can_commit = can_commit && !commit_message.trim().is_empty() && commit_pending.is_empty();

    rsx! {
        div { class: "shrink-0 bg-card/70 p-3",
            Textarea {
                variant: TextareaVariant::Outline,
                class: "min-h-8 w-full resize-none rounded-md border-0 bg-foreground/[0.035] px-2 py-1.5 text-[11px] shadow-none outline-none placeholder:text-muted-foreground focus:bg-foreground/[0.055] focus:ring-0",
                placeholder: translate("git-commit-message"),
                value: "{commit_message}",
                oninput: move |event: Event<FormData>| {
                    let _ = send(&GitCommitDraftRequest {
                        message: event.value(),
                    });
                },
                onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
            }
            div { class: "mt-1.5 flex items-center gap-1",
                span { class: "truncate text-[9px] text-muted-foreground", {translate("git-staged-changes")} " · {staged_count}" }
                Button {
                    variant: ButtonVariant::Primary,
                    class: "ml-auto h-6 shrink-0 rounded-md px-2 text-[10px] font-medium shadow-sm disabled:opacity-40",
                    disabled: !can_commit,
                    onclick: move |_| {
                        let _ = send(&GitCommitSubmitRequest);
                    },
                    {translate_with("git-commit", &[("count", TranslationValue::Number(staged_count as i64))])}
                }
            }
        }
    }
}
