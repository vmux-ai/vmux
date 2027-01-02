#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::tui::prelude::*;

use vmux_api::address::PageAddressUiState;
use vmux_api::input::KeyModifiers;
use vmux_api::page_location::PageLocationUiState;
use vmux_contract::git_ui::{
    BranchFilesRetryRequest, DiffRetryRequest, FetchRequest, KeyRequest, PullRequest, PushRequest,
    RepositoryRequest, ShortcutHelpRequest,
};
use vmux_git::state::{Panel, RepositoryUiState};
use vmux_git::ui::state::{NextRepositoryRequestId, PageState};

use super::dashboard::GitDashboard;
use super::modals::{
    BranchPromptModal, CommitComposerModal, DiscardConfirmModal, EmptyRepository, ShortcutHelpModal,
};

#[component]
pub fn Page() -> Element {
    use_theme();
    use_ui_state::<RepositoryUiState>();
    use_ui_state::<PageLocationUiState>();
    use_ui_state::<PageAddressUiState>();
    let state = PageState::from(());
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
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            on_key: move |key: TuiKeyEvent| {
                if key.code == TuiKeyCode::Esc && shortcut_help_visible() {
                    let _ = send(&ShortcutHelpRequest { visible: false });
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
                            if state.controller.read().focused_panel == Panel::Files
                                && !repo_root.is_empty() =>
                        {
                            commit_modal_open.set(true);
                            true
                        }
                        TuiKeyCode::Char('f')
                            if state.controller.read().focused_panel == Panel::Files
                                && !repo_root.is_empty() =>
                        {
                            let _ = send(&FetchRequest { path: repo_root });
                            true
                        }
                        TuiKeyCode::Char('p') if !repo_root.is_empty() => {
                            let _ = send(&PullRequest { path: repo_root });
                            true
                        }
                        TuiKeyCode::Char('P') if !repo_root.is_empty() => {
                            let _ = send(&PushRequest { path: repo_root });
                            true
                        }
                        TuiKeyCode::Char('r')
                            if state.controller.read().focused_panel == Panel::Files =>
                        {
                            if !snap.branch_files_error.is_empty() {
                                let _ = send(&BranchFilesRetryRequest);
                            } else if snap
                                .diff_viewport
                                .as_ref()
                                .is_some_and(|view| !view.error.is_empty())
                            {
                                let _ = send(&DiffRetryRequest);
                            } else if !repo_root.is_empty() {
                                let request_id = NextRepositoryRequestId::from(state).0;
                                let _ = send(&RepositoryRequest {
                                    request_id,
                                    ..RepositoryRequest::from(repo_root)
                                });
                            }
                            true
                        }
                        _ => false,
                    };
                    if handled {
                        return;
                    }
                }
                let web_key = match key.code {
                    TuiKeyCode::Char(' ') => " ".to_string(),
                    TuiKeyCode::Char(ch) => ch.to_string(),
                    TuiKeyCode::Enter => "Enter".to_string(),
                    TuiKeyCode::Esc => "Escape".to_string(),
                    TuiKeyCode::Backspace => "Backspace".to_string(),
                    TuiKeyCode::Tab | TuiKeyCode::BackTab => "Tab".to_string(),
                    TuiKeyCode::Up => "ArrowUp".to_string(),
                    TuiKeyCode::Down => "ArrowDown".to_string(),
                    TuiKeyCode::Left => "ArrowLeft".to_string(),
                    TuiKeyCode::Right => "ArrowRight".to_string(),
                    TuiKeyCode::Home => "Home".to_string(),
                    TuiKeyCode::End => "End".to_string(),
                    TuiKeyCode::PageUp => "PageUp".to_string(),
                    TuiKeyCode::PageDown => "PageDown".to_string(),
                    TuiKeyCode::Delete => "Delete".to_string(),
                    TuiKeyCode::Function(number) => format!("F{number}"),
                };
                let web_code = match key.code {
                    TuiKeyCode::Char(' ') => "Space".to_string(),
                    TuiKeyCode::Char(ch) if ch.is_ascii_alphabetic() => {
                        format!("Key{}", ch.to_ascii_uppercase())
                    }
                    TuiKeyCode::Char(ch) if ch.is_ascii_digit() => format!("Digit{ch}"),
                    _ => web_key.clone(),
                };
                let request = KeyRequest {
                    key: web_key,
                    code: web_code,
                    modifiers: KeyModifiers::from(key),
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
