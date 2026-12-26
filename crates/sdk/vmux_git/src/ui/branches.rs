#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dialog::{ConfirmDialog, PromptDialog};
use vmux_ui::components::error_state::ErrorState;
use vmux_ui::components::manager::ManagerSearch;
use vmux_ui::components::tree_row::FileTree;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::event::{
    GitBranchDraftRequest, GitBranchFileEntry, GitBranchFilesNextRequest,
    GitBranchFilesRetryRequest, GitBranchPromptCloseRequest, GitBranchSubmitRequest,
};
use crate::state::GitBranchPrompt;

use tree::{BranchFileTree, BranchFileTreeView};

mod rows;
mod tree;

#[component]
pub(super) fn BranchPromptDialog() -> Element {
    let state = use_context::<super::state::GitPageState>();
    let controller = (state.controller)();
    let draft = controller.branch_draft;
    let Some(prompt) = controller.branch_prompt else {
        return rsx! {};
    };
    match prompt {
        GitBranchPrompt::Create { .. } => {
            let submit_disabled = draft.trim().is_empty();
            rsx! {
                PromptDialog {
                    open: true,
                    title: translate("git-new-branch"),
                    value: draft,
                    placeholder: translate("git-new-branch"),
                    submit_disabled,
                    on_input: move |draft| {
                        let _ = send(&GitBranchDraftRequest { draft });
                    },
                    on_submit: move |_| {
                        let _ = send(&GitBranchSubmitRequest);
                    },
                    on_dismiss: move |_| {
                        let _ = send(&GitBranchPromptCloseRequest);
                    },
                }
            }
        }
        GitBranchPrompt::Delete { branch } => rsx! {
            ConfirmDialog {
                open: true,
                title: translate("git-delete-branch"),
                on_confirm: move |_| {
                    let _ = send(&GitBranchSubmitRequest);
                },
                on_dismiss: move |_| {
                    let _ = send(&GitBranchPromptCloseRequest);
                },
                code { class: "rounded-md bg-foreground/[0.05] px-2 py-1 text-sm text-foreground", "{branch}" }
            }
        },
    }
}

#[component]
pub(super) fn BranchesCard(
    files: Vec<GitBranchFileEntry>,
    files_ready: bool,
    files_total: u32,
    files_loading: bool,
    files_has_more: bool,
    files_error: String,
    selected_path_bytes: Vec<u8>,
    active_path: Signal<String>,
    file_query: Signal<String>,
    onfileselect: EventHandler<String>,
) -> Element {
    let _ = files_total;
    let mut file_query = file_query;
    let query = file_query().trim().to_lowercase();
    let visible_files = files
        .into_iter()
        .filter(|entry| query.is_empty() || entry.path.to_lowercase().contains(&query))
        .collect::<Vec<_>>();
    let tree = BranchFileTree::from_files(visible_files);
    let has_error = !files_error.is_empty();
    let empty = if !files_loading && has_error {
        Some(rsx! {
            ErrorState {
                class: "min-h-40".to_string(),
                message: files_error.clone(),
                on_retry: move |_| {
                    let _ = send(&GitBranchFilesRetryRequest);
                },
            }
        })
    } else if !files_loading {
        Some(rsx! {
            div { class: "flex flex-col items-center",
                div { class: "flex min-h-24 items-center justify-center px-3 text-center text-xs text-muted-foreground", {translate("git-no-changes")} }
                if files_has_more {
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Xs,
                        class: "w-full".to_string(),
                        onclick: move |_| {
                            let _ = send(&GitBranchFilesNextRequest);
                        },
                        {translate("common-expand")}
                    }
                }
            }
        })
    } else {
        None
    };
    let footer = (has_error && !tree.is_empty()).then(|| {
        rsx! {
            ErrorState {
                class: "min-h-24".to_string(),
                message: files_error,
                on_retry: move |_| {
                    let _ = send(&GitBranchFilesRetryRequest);
                },
            }
        }
    });
    rsx! {
        FileTree {
            vmux_ui::components::manager::ManagerSearchRow {
                ManagerSearch {
                    value: file_query(),
                    placeholder: translate("common-filter"),
                    onsearch: move |value| file_query.set(value),
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        if event.key() == Key::Escape {
                            event.prevent_default();
                            file_query.set(String::new());
                        }
                    },
                }
            }
            BranchFileTreeView {
                tree,
                files_ready,
                files_loading,
                files_has_more: files_has_more && !has_error,
                selected_path_bytes,
                active_path,
                empty,
                footer,
                onfileselect,
            }
        }
    }
}
