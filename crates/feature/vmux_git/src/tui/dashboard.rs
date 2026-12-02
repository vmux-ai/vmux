#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_tui_dom::prelude::*;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use crate::event::GitPanelSelectRequest;
use crate::state::GitPanel;
use crate::ui::state::GitPageState;

use super::diff::DiffPane;
use super::panels::{BranchesPanel, ChangesPanel, CommitsPanel, StashPanel};

#[component]
pub(super) fn GitDashboard(on_open_commit: EventHandler<()>) -> Element {
    let state = use_context::<GitPageState>();
    let mut sidebar_cols = use_signal(|| 32u16);
    let mut dragging = use_signal(|| false);

    let panel = state.controller.read().focused_panel;

    rsx! {
        View {
            direction: FlexDirection::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            GitHeader { on_open_commit }
            Rule { fg: Color::Ansi(8) }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                View {
                    direction: FlexDirection::Column,
                    width: Val::Px(f32::from(sidebar_cols())),
                    min_width: Val::Px(18.0),
                    height: Val::Percent(100.0),
                    match panel {
                        GitPanel::Files => rsx! { ChangesPanel {} },
                        GitPanel::Branches => rsx! { BranchesPanel {} },
                        GitPanel::Commits => rsx! { CommitsPanel {} },
                        GitPanel::Stash => rsx! { StashPanel {} },
                    }
                }
                Rule {
                    vertical: true,
                    fg: if dragging() { Color::Ansi(6) } else { Color::Ansi(8) },
                    on_mouse: move |mouse: TuiMouseEvent| match mouse.kind {
                        TuiMouseKind::Down(TuiMouseButton::Left) => dragging.set(true),
                        TuiMouseKind::Drag(TuiMouseButton::Left) if dragging() => {
                            sidebar_cols.set(mouse.col.clamp(18, 60));
                        }
                        TuiMouseKind::Up(_) => dragging.set(false),
                        _ => {}
                    },
                }
                DiffPane {}
            }
            Rule { fg: Color::Ansi(8) }
            GitFooter {}
        }
    }
}

#[component]
fn GitHeader(on_open_commit: EventHandler<()>) -> Element {
    let state = use_context::<GitPageState>();
    let snap = state.snapshot.read();
    let controller = state.controller.read();
    let repo_name = snap
        .repository
        .as_ref()
        .map(|repo| repo.repo_name.clone())
        .unwrap_or_else(|| translate("git-title"));
    let branch = snap
        .repository
        .as_ref()
        .map(|repo| repo.branch.clone())
        .unwrap_or_default();
    let ahead = snap.repository.as_ref().map_or(0, |repo| repo.ahead);
    let behind = snap.repository.as_ref().map_or(0, |repo| repo.behind);
    let status_text = if !snap.message.is_empty() {
        snap.message.clone()
    } else if let Some(result) = &snap.result {
        result.message.clone()
    } else {
        String::new()
    };
    let active = controller.focused_panel;
    let can_commit = controller.operations.commit;
    let staged_count = snap.repository.as_ref().map_or(0, |repo| {
        repo.files.iter().filter(|file| file.staged).count()
    });
    let commit_label = translate_with(
        "git-commit",
        &[("count", TranslationValue::Number(staged_count as i64))],
    );

    rsx! {
        View {
            direction: FlexDirection::Row,
            width: Val::Percent(100.0),
            height: Val::Px(1.0),
            column_gap: 1,
            Badge {
                label: repo_name,
                fg: Color::Rgb(15, 20, 28),
                bg: Color::Rgb(110, 180, 255),
            }
            if !branch.is_empty() {
                Text {
                    text: format!("⎇ {branch}"),
                    fg: Color::Rgb(140, 220, 160),
                    bold: true,
                }
            }
            if ahead > 0 || behind > 0 {
                Text {
                    text: format!("↑{ahead} ↓{behind}"),
                    fg: Color::Rgb(235, 195, 110),
                }
            }
            PanelTab { panel: GitPanel::Files, index: 1, label: translate("git-files"), active }
            PanelTab { panel: GitPanel::Branches, index: 2, label: translate("git-branches"), active }
            PanelTab { panel: GitPanel::Commits, index: 3, label: translate("git-commits"), active }
            PanelTab { panel: GitPanel::Stash, index: 4, label: translate("git-stashes"), active }
            if can_commit {
                View {
                    on_mouse: move |mouse: TuiMouseEvent| {
                        if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                            on_open_commit.call(());
                        }
                    },
                    Badge {
                        label: commit_label,
                        fg: Color::Rgb(15, 20, 28),
                        bg: Color::Rgb(130, 215, 145),
                    }
                }
            }
            if !status_text.is_empty() {
                Text {
                    text: status_text,
                    fg: Color::Rgb(240, 170, 110),
                    flex_grow: 1.0,
                }
            }
        }
    }
}

#[component]
fn PanelTab(panel: GitPanel, index: u8, label: String, active: GitPanel) -> Element {
    let selected = panel == active;
    rsx! {
        View {
            on_mouse: move |mouse: TuiMouseEvent| {
                if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                    let _ = send(&GitPanelSelectRequest { panel });
                }
            },
            Text {
                text: format!("[{index}] {label}"),
                fg: if selected { Color::Rgb(250, 250, 255) } else { Color::Ansi(7) },
                bg: if selected { Color::Rgb(50, 75, 120) } else { Color::Reset },
                bold: selected,
                dim: !selected,
            }
        }
    }
}

#[component]
fn GitFooter() -> Element {
    rsx! {
        View {
            direction: FlexDirection::Row,
            width: Val::Percent(100.0),
            height: Val::Px(1.0),
            column_gap: 2,
            KeyHint { shortcut: "1-4".to_string(), label: translate("git-shortcut-panels"), key_fg: Color::Ansi(6) }
            KeyHint { shortcut: "space".to_string(), label: translate("git-toggle-stage"), key_fg: Color::Ansi(6) }
            KeyHint { shortcut: "c".to_string(), label: translate("git-commit-message"), key_fg: Color::Ansi(6) }
            KeyHint { shortcut: "x".to_string(), label: translate("git-discard"), key_fg: Color::Ansi(6) }
            KeyHint { shortcut: "?".to_string(), label: translate("git-shortcut-help"), key_fg: Color::Ansi(6) }
        }
    }
}
