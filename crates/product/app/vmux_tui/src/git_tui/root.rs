#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::tui::prelude::*;

use vmux_api::address::PageAddressUiState;
use vmux_api::page_location::PageLocationUiState;
use vmux_git::event::{
    GitBranchFilesRetryRequest, GitDiffRetryRequest, GitFetchRequest, GitKeyRequest,
    GitPullRequest, GitPushRequest, GitRepositoryRequest, GitShortcutHelpRequest,
};
use vmux_git::state::{GitPanel, GitUiState};
use vmux_git::ui::state::GitPageState;

use super::dashboard::GitDashboard;
use super::modals::{
    BranchPromptModal, CommitComposerModal, DiscardConfirmModal, EmptyRepository, ShortcutHelpModal,
};

#[component]
pub fn Page() -> Element {
    use_theme();
    use_ui_state::<GitUiState>();
    use_ui_state::<PageLocationUiState>();
    use_ui_state::<PageAddressUiState>();
    let state = GitPageState::use_state();
    use_context_provider(|| state);
    let mut commit_modal_open = use_signal(|| false);
    let snapshot = state.snapshot;
    let controller = state.controller;

    let repo_loaded = use_memo(move || snapshot.read().repository.is_some());
    let initial_loading =
        use_memo(move || snapshot.read().loading && snapshot.read().repository.is_none());
    let shortcut_help_visible = use_memo(move || controller.read().shortcut_help_visible);
    let branch_prompt_visible = use_memo(move || controller.read().branch_prompt.is_some());
    let discard_confirm_visible = use_memo(move || !controller.read().confirm_discard.is_empty());

    rsx! {
        View {
            direction: FlexDirection::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            on_key: move |key: TuiKeyEvent| {
                if key.code == TuiKeyCode::Esc && shortcut_help_visible() {
                    let _ = send(&GitShortcutHelpRequest { visible: false });
                    return;
                }
                if !key.modifiers.ctrl && !key.modifiers.alt && !key.modifiers.super_key {
                    let snap = state.snapshot.read();
                    let repo_root = snap
                        .repository
                        .as_ref()
                        .map(|repo| repo.repo_root.clone())
                        .unwrap_or_default();
                    let handled = match key.code {
                        TuiKeyCode::Char('c')
                            if state.controller.read().focused_panel == GitPanel::Files
                                && !repo_root.is_empty() =>
                        {
                            commit_modal_open.set(true);
                            true
                        }
                        TuiKeyCode::Char('f')
                            if state.controller.read().focused_panel == GitPanel::Files
                                && !repo_root.is_empty() =>
                        {
                            let _ = send(&GitFetchRequest { path: repo_root });
                            true
                        }
                        TuiKeyCode::Char('p') if !repo_root.is_empty() => {
                            let _ = send(&GitPullRequest { path: repo_root });
                            true
                        }
                        TuiKeyCode::Char('P') if !repo_root.is_empty() => {
                            let _ = send(&GitPushRequest { path: repo_root });
                            true
                        }
                        TuiKeyCode::Char('r')
                            if state.controller.read().focused_panel == GitPanel::Files =>
                        {
                            if !snap.branch_files_error.is_empty() {
                                let _ = send(&GitBranchFilesRetryRequest);
                            } else if snap
                                .diff_viewport
                                .as_ref()
                                .is_some_and(|view| !view.error.is_empty())
                            {
                                let _ = send(&GitDiffRetryRequest);
                            } else if !repo_root.is_empty() {
                                state.request_repository(GitRepositoryRequest::at(repo_root));
                            }
                            true
                        }
                        _ => false,
                    };
                    if handled {
                        return;
                    }
                }
                let request = GitKeyRequest {
                    key: key.web_key(),
                    code: key.web_code(),
                    modifiers: key.effective_modifiers(),
                    repeat: key.repeat,
                };
                let _ = send(&request);
            },
            if initial_loading() {
                MatrixRain {}
            } else if repo_loaded() {
                GitDashboard {
                    on_open_commit: move |_| commit_modal_open.set(true),
                }
            } else {
                EmptyRepository {}
            }
            if commit_modal_open() {
                CommitComposerModal {
                    on_close: move |_| commit_modal_open.set(false),
                }
            }
            if branch_prompt_visible() {
                BranchPromptModal {}
            }
            if discard_confirm_visible() {
                DiscardConfirmModal {}
            }
            if shortcut_help_visible() {
                ShortcutHelpModal {}
            }
        }
    }
}
