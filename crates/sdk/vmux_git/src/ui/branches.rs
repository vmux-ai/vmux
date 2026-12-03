#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::dialog::{DialogContent, DialogRoot, DialogTitle};
use vmux_ui::components::error_state::ErrorState;
use vmux_ui::components::manager::ManagerSearch;
use vmux_ui::components::tree_row::{FileTree, FileTreeScroller, FileTreeSkeleton};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::scroll::ScrollPreload;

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
    let title = match &prompt {
        GitBranchPrompt::Create { .. } => translate("git-new-branch"),
        GitBranchPrompt::Delete { .. } => translate("git-delete-branch"),
    };
    let is_create = matches!(prompt, GitBranchPrompt::Create { .. });
    let submit_ready = !draft.trim().is_empty();
    rsx! {
        DialogRoot {
            open: true,
            on_open_change: move |open: bool| {
                if !open {
                    let _ = send(&GitBranchPromptCloseRequest);
                }
            },
            attributes: vec![],
            DialogContent { class: "max-w-[360px] p-4", attributes: vec![],
                DialogTitle { attributes: vec![], "{title}" }
                if is_create {
                    input {
                        class: "w-full rounded-md border border-border bg-foreground/[0.04] px-3 py-2 text-sm text-foreground outline-none transition-colors focus:border-primary/50",
                        autofocus: true,
                        value: "{draft}",
                        placeholder: translate("git-new-branch"),
                        oninput: move |event: Event<FormData>| {
                            let _ = send(&GitBranchDraftRequest { draft: event.value() });
                        },
                        onkeydown: move |event: KeyboardEvent| {
                            event.stop_propagation();
                            if event.key() == Key::Enter && submit_ready {
                                event.prevent_default();
                                let _ = send(&GitBranchSubmitRequest);
                            }
                        },
                    }
                } else if let GitBranchPrompt::Delete { branch } = &prompt {
                    code { class: "rounded-md bg-foreground/[0.05] px-2 py-1 text-sm text-foreground", "{branch}" }
                }
                div { class: "flex justify-end gap-2",
                    Button {
                        size: ButtonSize::Xs,
                        variant: ButtonVariant::Ghost,
                        onclick: move |_| {
                            let _ = send(&GitBranchPromptCloseRequest);
                        },
                        {translate("common-cancel")}
                    }
                    Button {
                        size: ButtonSize::Xs,
                        variant: if is_create { ButtonVariant::Primary } else { ButtonVariant::Destructive },
                        disabled: is_create && !submit_ready,
                        onclick: move |_| {
                            let _ = send(&GitBranchSubmitRequest);
                        },
                        {if is_create { translate("common-save") } else { translate("common-delete") }}
                    }
                }
            }
        }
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
    let mut file_query = file_query;
    let query = file_query().trim().to_lowercase();
    let files_empty = files.is_empty();
    let visible_files = files
        .into_iter()
        .filter(|entry| query.is_empty() || entry.path.to_lowercase().contains(&query))
        .collect::<Vec<_>>();
    let visible_file_count = visible_files.len();
    let tree = BranchFileTree::from_files(visible_files);
    rsx! {
        FileTree {
            vmux_ui::components::manager::ManagerSearchRow {
                ManagerSearch {
                    value: file_query(),
                    placeholder: translate("common-filter"),
                    onsearch: move |value| file_query.set(value),
                    onkeydown: move |event: KeyboardEvent| {
                        if event.key() == Key::Escape {
                            event.prevent_default();
                            file_query.set(String::new());
                        }
                    },
                }
            }
            FileTreeScroller {
                class: "flex-1 px-2 pb-2".to_string(),
                onscroll: move |event: Event<ScrollData>| {
                    if ScrollPreload::LIST.reached(&event) && files_has_more && !files_loading {
                        let _ = send(&GitBranchFilesNextRequest);
                    }
                },
                if files_loading && files_empty {
                    FileTreeSkeleton { rows: 4, class: "py-2" }
                } else if !files_error.is_empty() {
                    ErrorState {
                        class: "min-h-40".to_string(),
                        message: files_error,
                        on_retry: move |_| {
                            let _ = send(&GitBranchFilesRetryRequest);
                        },
                    }
                } else if tree.is_empty() {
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
                } else {
                    div {
                        aria_disabled: !files_ready,
                        class: if files_ready { "" } else { "pointer-events-none opacity-45" },
                        BranchFileTreeView {
                            tree,
                            selected_path_bytes: selected_path_bytes.clone(),
                            active_path,
                            onfileselect,
                        }
                    }
                    if !files_loading && files_has_more {
                        div {
                            key: "branch-files-next-{visible_file_count}",
                            class: "h-1",
                            onvisible: move |_| {
                                let _ = send(&GitBranchFilesNextRequest);
                            },
                        }
                    }
                }
            }
        }
    }
}
