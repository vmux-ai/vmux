#![allow(non_snake_case)]

use std::path::Path;

use dioxus::prelude::*;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::tui::prelude::*;

use vmux_contract::git_ui::{
    BranchDraftRequest, BranchPromptCloseRequest, BranchSubmitRequest, CommitDraftRequest,
    CommitSubmitRequest, DirectoryActivateRequest, DirectoryParentRequest,
    DirectoryToggleHiddenRequest, DiscardRequest, KeyRequest, RepositoryRequest,
    ShortcutHelpRequest,
};
use vmux_git::state::BranchPrompt;
use vmux_git::ui::state::{NextRepositoryRequestId, PageState};

#[component]
pub(super) fn CommitComposerModal(on_close: EventHandler<()>) -> Element {
    let state = use_context::<PageState>();
    let message = state.controller.read().commit_message.clone();
    let pending = !state.controller.read().commit_pending.is_empty();

    rsx! {
        Modal {
            border_color: Color::Rgb(110, 180, 255),
            bg: Color::Rgb(22, 26, 36),
            on_key: move |key: TuiKeyEvent| {
                if key.code == TuiKeyCode::Esc {
                    on_close.call(());
                }
            },
            View {
                direction: Direction::Column,
                row_gap: 1,
                Text { text: translate("git-commit-message"), bold: true, fg: Color::Rgb(110, 180, 255) }
                TextInput {
                    id: Some("git-commit-input".to_string()),
                    value: message,
                    placeholder: translate("git-commit-message"),
                    multiline: true,
                    focused: true,
                    height: Val::Px(4.0),
                    border: BorderStyle::Single,
                    border_color: Color::Ansi(8),
                    on_change: move |event: TextChangeEvent| {
                        let _ = send(&CommitDraftRequest {
                            message: event.value,
                        });
                    },
                    on_submit: move |_| {
                        if !pending {
                            let _ = send(&CommitSubmitRequest);
                            on_close.call(());
                        }
                    },
                    on_key: move |key: TuiKeyEvent| {
                        if key.code == TuiKeyCode::Esc {
                            on_close.call(());
                        }
                    },
                }
                View {
                    direction: Direction::Row,
                    column_gap: 2,
                    KeyHint { shortcut: "Ctrl+Enter".to_string(), label: translate("git-commit-message"), key_fg: Color::Rgb(120, 220, 140) }
                    KeyHint { shortcut: "Esc".to_string(), label: translate("common-cancel"), key_fg: Color::Ansi(8) }
                }
            }
        }
    }
}

#[component]
pub(super) fn BranchPromptModal() -> Element {
    let state = use_context::<PageState>();
    let controller = state.controller.read();
    let Some(prompt) = controller.branch_prompt.clone() else {
        return rsx! {};
    };
    let draft = controller.branch_draft.clone();

    match prompt {
        BranchPrompt::Create { base } => rsx! {
            Modal {
                border_color: Color::Rgb(110, 180, 255),
                bg: Color::Rgb(22, 26, 36),
                on_key: move |key: TuiKeyEvent| {
                    if key.code == TuiKeyCode::Esc {
                        let _ = send(&BranchPromptCloseRequest);
                    }
                },
                View {
                    direction: Direction::Column,
                    row_gap: 1,
                    Text { text: format!("{} ({base})", translate("git-new-branch")), bold: true }
                    TextInput {
                        id: Some("git-branch-input".to_string()),
                        value: draft,
                        focused: true,
                        border: BorderStyle::Single,
                        on_change: move |event: TextChangeEvent| {
                            let _ = send(&BranchDraftRequest { draft: event.value });
                        },
                        on_submit: move |_| {
                            let _ = send(&BranchSubmitRequest);
                        },
                        on_key: move |key: TuiKeyEvent| {
                            if key.code == TuiKeyCode::Esc {
                                let _ = send(&BranchPromptCloseRequest);
                            }
                        },
                    }
                }
            }
        },
        BranchPrompt::Delete { branch } => rsx! {
            Modal {
                border_color: Color::Rgb(240, 110, 110),
                bg: Color::Rgb(34, 20, 24),
                on_key: move |key: TuiKeyEvent| match key.code {
                    TuiKeyCode::Enter | TuiKeyCode::Char('y' | 'Y') => {
                        let _ = send(&BranchSubmitRequest);
                    }
                    TuiKeyCode::Esc | TuiKeyCode::Char('n' | 'N') => {
                        let _ = send(&BranchPromptCloseRequest);
                    }
                    _ => {}
                },
                View {
                    direction: Direction::Column,
                    row_gap: 1,
                    Text {
                        text: format!("{}: {branch}", translate("git-delete-branch")),
                        fg: Color::Rgb(245, 130, 130),
                        bold: true,
                    }
                    View {
                        direction: Direction::Row,
                        column_gap: 2,
                        KeyHint { shortcut: "Enter/y".to_string(), label: translate("git-delete-branch"), key_fg: Color::Rgb(245, 120, 120) }
                        KeyHint { shortcut: "Esc/n".to_string(), label: translate("common-cancel"), key_fg: Color::Ansi(8) }
                    }
                }
            }
        },
    }
}

#[component]
pub(super) fn DiscardConfirmModal() -> Element {
    let state = use_context::<PageState>();
    let controller = state.controller.read();
    let snap = state.snapshot.read();
    let target_bytes = controller.confirm_discard.clone();
    let target_path = String::from_utf8_lossy(&target_bytes).into_owned();
    let repo_root = snap
        .repository
        .as_ref()
        .map(|repo| repo.repo_root.clone())
        .unwrap_or_default();
    let abs_path = if repo_root.is_empty() {
        target_path.clone()
    } else {
        Path::new(&repo_root)
            .join(&target_path)
            .to_string_lossy()
            .into_owned()
    };

    rsx! {
        Modal {
            border_color: Color::Rgb(240, 110, 110),
            bg: Color::Rgb(34, 20, 24),
            on_key: move |key: TuiKeyEvent| match key.code {
                TuiKeyCode::Enter | TuiKeyCode::Char('y' | 'Y' | 'x') => {
                    let _ = send(&DiscardRequest {
                        repo_root: repo_root.clone(),
                        path: abs_path.clone(),
                        path_bytes: target_bytes.clone(),
                    });
                }
                TuiKeyCode::Esc | TuiKeyCode::Char('n' | 'N') => {
                    let _ = send(&KeyRequest {
                        key: "Escape".to_string(),
                        code: "Escape".to_string(),
                        modifiers: Default::default(),
                        repeat: false,
                    });
                }
                _ => {}
            },
            View {
                direction: Direction::Column,
                row_gap: 1,
                Text {
                    text: format!("{}: {target_path}", translate("git-discard")),
                    fg: Color::Rgb(245, 130, 130),
                    bold: true,
                }
                View {
                    direction: Direction::Row,
                    column_gap: 2,
                    KeyHint { shortcut: "Enter/y".to_string(), label: translate("git-discard"), key_fg: Color::Rgb(245, 120, 120) }
                    KeyHint { shortcut: "Esc/n".to_string(), label: translate("common-cancel"), key_fg: Color::Ansi(8) }
                }
            }
        }
    }
}

#[component]
pub(super) fn ShortcutHelpModal() -> Element {
    let entries = [
        ("1-4 / Tab", translate("git-shortcut-panels")),
        ("j / k / ↑ / ↓", translate("git-shortcut-next")),
        ("Space", translate("git-toggle-stage")),
        ("a", translate("git-stage-all")),
        ("c", translate("git-commit-message")),
        ("x", translate("git-discard")),
        ("s", translate("git-stash")),
        ("f / p / P", translate("git-fetch")),
        ("?", translate("git-shortcut-help")),
    ];
    rsx! {
        Modal {
            border_color: Color::Rgb(110, 180, 255),
            bg: Color::Rgb(22, 26, 36),
            on_key: move |key: TuiKeyEvent| {
                if matches!(key.code, TuiKeyCode::Esc | TuiKeyCode::Char('?' | 'q')) {
                    let _ = send(&ShortcutHelpRequest { visible: false });
                }
            },
            View {
                direction: Direction::Column,
                row_gap: 0,
                Text { text: translate("git-shortcut-title"), bold: true, fg: Color::Rgb(110, 180, 255) }
                Rule { fg: Color::Ansi(8) }
                for (shortcut, label) in entries {
                    KeyHint {
                        shortcut: shortcut.to_string(),
                        label,
                        key_fg: Color::Rgb(235, 195, 110),
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn EmptyRepository() -> Element {
    let state = use_context::<PageState>();
    let snap = state.snapshot.read();
    let workspace = snap.workspace.clone();
    let projects = state.projects.read().rows.clone();

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            padding: EdgeInsets::from(1),
            row_gap: 1,
            Text { text: translate("git-title"), bold: true, fg: Color::Rgb(110, 180, 255) }
            if !workspace.is_empty() {
                Text { text: workspace, fg: Color::Ansi(8) }
            }
            if !snap.message.is_empty() {
                Text { text: snap.message.clone(), fg: Color::Rgb(240, 170, 110) }
            }
            View {
                direction: Direction::Row,
                column_gap: 2,
                View {
                    on_mouse: move |mouse: TuiMouseEvent| {
                        if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                            let _ = send(&DirectoryParentRequest);
                        }
                    },
                    Text { text: "[..]".to_string(), fg: Color::Ansi(6), bold: true }
                }
                View {
                    on_mouse: move |mouse: TuiMouseEvent| {
                        if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                            let _ = send(&DirectoryToggleHiddenRequest);
                        }
                    },
                    Text { text: "[hidden]".to_string(), fg: Color::Ansi(8) }
                }
                View {
                    on_mouse: move |mouse: TuiMouseEvent| {
                        if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                            let _ = send(&DirectoryActivateRequest);
                        }
                    },
                    Text { text: "[open]".to_string(), fg: Color::Rgb(120, 220, 140), bold: true }
                }
            }
            for project in projects {
                {
                    let path = project.path.clone();
                    let label = project.label.clone();
                    let branch = project.branch.clone();
                    let text = format!("{} ({})", project.label, project.display_path);
                    rsx! {
                        View {
                            on_mouse: move |mouse: TuiMouseEvent| {
                                if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                    let request_id = NextRepositoryRequestId::from(state).0;
                                    let _ = send(&RepositoryRequest {
                                        path: path.clone(),
                                        label: label.clone(),
                                        branch: branch.clone(),
                                        request_id,
                                        ..Default::default()
                                    });
                                }
                            },
                            Text { text }
                        }
                    }
                }
            }
        }
    }
}
