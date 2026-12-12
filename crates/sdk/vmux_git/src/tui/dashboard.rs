#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_tui_dom::prelude::*;
use vmux_tui_dom::theme::ThemeStore;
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
    let mut sidebar_cols = use_signal(|| 22u16);
    let mut dragging = use_signal(|| false);
    let preset = ThemeStore::load();
    let p = preset.palette();
    let rule_fg = Color::from(p.bg.lift(p.fg, 22));
    let drag_fg = Color::from(p.primary);

    let panel = state.controller.read().focused_panel;

    rsx! {
        View {
            direction: FlexDirection::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: Color::from(p.bg),
            fg: Color::from(p.fg),
            GitHeader { on_open_commit }
            Rule { fg: rule_fg }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                View {
                    direction: FlexDirection::Column,
                    width: Val::Px(f32::from(sidebar_cols())),
                    min_width: Val::Px(16.0),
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
                    fg: if dragging() { drag_fg } else { rule_fg },
                    on_mouse: move |mouse: TuiMouseEvent| match mouse.kind {
                        TuiMouseKind::Down(TuiMouseButton::Left) => dragging.set(true),
                        TuiMouseKind::Drag(TuiMouseButton::Left) if dragging() => {
                            sidebar_cols.set(mouse.col.clamp(16, 48));
                        }
                        TuiMouseKind::Up(_) => dragging.set(false),
                        _ => {}
                    },
                }
                DiffPane {}
            }
            Rule { fg: rule_fg }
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
    let preset = ThemeStore::load();
    let p = preset.palette();
    let active_fg = if preset.is_light() {
        Color::Rgb(255, 255, 255)
    } else {
        Color::from(p.bg)
    };
    let active_bg = Color::from(p.primary);
    let inactive_fg = Color::from(p.muted);
    rsx! {
        View {
            on_mouse: move |mouse: TuiMouseEvent| {
                if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                    let _ = send(&GitPanelSelectRequest { panel });
                }
            },
            Text {
                text: format!("[{index}] {label}"),
                fg: if selected { active_fg } else { inactive_fg },
                bg: if selected { active_bg } else { Color::Reset },
                bold: selected,
            }
        }
    }
}

#[component]
fn GitFooter() -> Element {
    let p = ThemeStore::load().palette();
    let key_fg = Color::from(p.primary);
    let label_fg = Color::from(p.muted);
    rsx! {
        View {
            direction: FlexDirection::Row,
            width: Val::Percent(100.0),
            height: Val::Px(1.0),
            column_gap: 2,
            KeyHint { shortcut: "1-4".to_string(), label: translate("git-shortcut-panels"), key_fg, label_fg }
            KeyHint { shortcut: "space".to_string(), label: translate("git-toggle-stage"), key_fg, label_fg }
            KeyHint { shortcut: "c".to_string(), label: translate("git-commit-message"), key_fg, label_fg }
            KeyHint { shortcut: "x".to_string(), label: translate("git-discard"), key_fg, label_fg }
            KeyHint { shortcut: "?".to_string(), label: translate("git-shortcut-help"), key_fg, label_fg }
        }
    }
}
