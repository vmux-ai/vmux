#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::protocol::ApprovalDecision;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};
use vmux_ui::tui::prelude::*;

use super::contract::{
    PendingApproval, RunStatusKind, StartApproveToolRequest, StartResumeSessionRequest,
    StartSelectAgentRequest, StartSelectModeRequest, StartSelectModelRequest, StartTuiUiState,
};
use super::transcript::StartColors;

pub const SLASH_COMMANDS: &[(&str, &str)] = &[
    ("/agent", "Switch ACP agent"),
    ("/model", "Switch model"),
    ("/mode", "Switch agent mode"),
    ("/resume", "Resume recent session"),
    ("/new", "Start a fresh session"),
    ("/clear", "Clear visible transcript"),
    ("/help", "Show keyboard shortcuts"),
    ("/exit", "Detach and exit"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind {
    Agent,
    Model,
    Mode,
    Resume,
    Help,
}

#[component]
pub fn ComposerBar(
    value: String,
    caret: usize,
    #[props(default = true)] focused: bool,
    state: StartTuiUiState,
    on_change: EventHandler<TextChangeEvent>,
    on_submit: EventHandler<String>,
    on_key: EventHandler<TuiKeyEvent>,
) -> Element {
    let c = StartColors::default();
    let streaming = state.run_status == RunStatusKind::Streaming;
    let ctrl_c_label = if streaming {
        translate("common-stop")
    } else {
        translate("common-close")
    };
    let placeholder = format!("{} (/, @)", translate("agent-prompt"));

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            bg: c.bg_surface,
            Rule { fg: c.border_muted }
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                padding: EdgeInsets::from((1, 0)),
                column_gap: 1,
                Text { text: "❯".to_string(), fg: c.fg_accent, bold: true }
                TextInput {
                    id: Some("start-composer".to_string()),
                    value,
                    caret: Some(caret),
                    placeholder,
                    focused,
                    width: Val::Percent(100.0),
                    height: Val::Px(1.0),
                    fg: c.fg_primary,
                    bg: c.bg_surface,
                    on_change,
                    on_submit,
                    on_key,
                }
            }
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                padding: EdgeInsets::from((1, 0)),
                column_gap: 2,
                KeyHint { shortcut: "Enter".to_string(), label: translate("mobile-chat-send"), key_fg: c.fg_accent, label_fg: c.fg_muted }
                KeyHint { shortcut: "S-Tab".to_string(), label: translate("schema-mode"), key_fg: c.fg_accent, label_fg: c.fg_muted }
                KeyHint { shortcut: "Ctrl+O".to_string(), label: translate("common-expand"), key_fg: c.fg_accent, label_fg: c.fg_muted }
                KeyHint { shortcut: "Ctrl+C".to_string(), label: ctrl_c_label, key_fg: c.fg_accent, label_fg: c.fg_muted }
            }
        }
    }
}

#[component]
pub fn SlashPopover(matches: Vec<(String, String)>, selected: usize) -> Element {
    let c = StartColors::default();
    let height = (matches.len().min(8) as f32) + 2.0;
    rsx! {
        Popover {
            left: Val::Px(2.0),
            top: Val::Percent(52.0),
            width: Val::Px(44.0),
            height: Val::Px(height),
            border: BorderStyle::Rounded,
            border_color: c.fg_accent,
            bg: c.bg_panel,
            fg: c.fg_primary,
            View {
                direction: Direction::Column,
                width: Val::Percent(100.0),
                for (index, (cmd, desc)) in matches.iter().take(8).enumerate() {
                    View {
                        direction: Direction::Row,
                        column_gap: 1,
                        bg: if index == selected { c.bg_pill } else { Color::Reset },
                        Text { text: cmd.clone(), fg: c.fg_accent, bold: index == selected }
                        Text { text: desc.clone(), fg: c.fg_muted }
                    }
                }
            }
        }
    }
}

#[component]
pub fn FilePopover(files: Vec<String>, selected: usize) -> Element {
    let c = StartColors::default();
    let height = (files.len().min(8) as f32) + 2.0;
    rsx! {
        Popover {
            left: Val::Px(2.0),
            top: Val::Percent(52.0),
            width: Val::Px(56.0),
            height: Val::Px(height),
            border: BorderStyle::Rounded,
            border_color: c.fg_green,
            bg: c.bg_panel,
            fg: c.fg_primary,
            View {
                direction: Direction::Column,
                width: Val::Percent(100.0),
                for (index, file) in files.iter().take(8).enumerate() {
                    View {
                        bg: if index == selected { c.bg_pill } else { Color::Reset },
                        Text {
                            text: format!("@{file}"),
                            fg: if index == selected { c.fg_green } else { c.fg_primary },
                            bold: index == selected,
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn ApprovalModal(approval: PendingApproval) -> Element {
    let c = StartColors::default();
    let title = translate_with(
        "agent-allow-tool",
        &[(
            "tool",
            TranslationValue::String(approval.tool_name.as_str()),
        )],
    );
    let call_id_key = approval.call_id.clone();
    let call_id_allow = approval.call_id.clone();
    let call_id_always = approval.call_id.clone();
    let call_id_deny = approval.call_id.clone();

    rsx! {
        Modal {
            id: Some("start-approval-modal".to_string()),
            width: Val::Percent(70.0),
            border: BorderStyle::Rounded,
            border_color: c.fg_yellow,
            bg: c.bg_panel,
            fg: c.fg_primary,
            on_key: move |key: TuiKeyEvent| {
                let decision = match key.code {
                    TuiKeyCode::Char('y' | 'Y') | TuiKeyCode::Enter => Some(ApprovalDecision::Allow),
                    TuiKeyCode::Char('a' | 'A') => Some(ApprovalDecision::AllowAlways),
                    TuiKeyCode::Char('n' | 'N') | TuiKeyCode::Esc => Some(ApprovalDecision::Deny),
                    _ => None,
                };
                if let Some(decision) = decision {
                    let _ = send(&StartApproveToolRequest {
                        call_id: call_id_key.clone(),
                        decision,
                    });
                }
            },
            View {
                direction: Direction::Column,
                width: Val::Percent(100.0),
                row_gap: 1,
                Text { text: title, fg: c.fg_yellow, bold: true }
                if !approval.args_preview.is_empty() {
                    Text { text: approval.args_preview, fg: c.fg_muted, wrap: TextWrap::Wrap }
                }
                View {
                    direction: Direction::Row,
                    column_gap: 2,
                    View {
                        on_mouse: move |event: TuiMouseEvent| {
                            if matches!(event.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                let _ = send(&StartApproveToolRequest {
                                    call_id: call_id_allow.clone(),
                                    decision: ApprovalDecision::Allow,
                                });
                            }
                        },
                        KeyHint { shortcut: "y".to_string(), label: translate("agent-allow"), key_fg: c.fg_green, label_fg: c.fg_primary }
                    }
                    View {
                        on_mouse: move |event: TuiMouseEvent| {
                            if matches!(event.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                let _ = send(&StartApproveToolRequest {
                                    call_id: call_id_always.clone(),
                                    decision: ApprovalDecision::AllowAlways,
                                });
                            }
                        },
                        KeyHint { shortcut: "a".to_string(), label: translate("agent-allow-always"), key_fg: c.fg_accent, label_fg: c.fg_primary }
                    }
                    View {
                        on_mouse: move |event: TuiMouseEvent| {
                            if matches!(event.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                let _ = send(&StartApproveToolRequest {
                                    call_id: call_id_deny.clone(),
                                    decision: ApprovalDecision::Deny,
                                });
                            }
                        },
                        KeyHint { shortcut: "n".to_string(), label: translate("agent-deny"), key_fg: c.fg_red, label_fg: c.fg_primary }
                    }
                }
            }
        }
    }
}

#[component]
pub fn PickerModal(
    kind: PickerKind,
    state: StartTuiUiState,
    selected: usize,
    on_select: EventHandler<usize>,
    on_close: EventHandler<()>,
) -> Element {
    let c = StartColors::default();
    let items: Vec<(String, String)> = match kind {
        PickerKind::Agent => state
            .agents
            .iter()
            .map(|agent| (agent.id.clone(), agent.name.clone()))
            .collect(),
        PickerKind::Model => state
            .models
            .iter()
            .map(|model| (model.value.clone(), model.name.clone()))
            .collect(),
        PickerKind::Mode => state
            .modes
            .iter()
            .map(|mode| (mode.value.clone(), mode.name.clone()))
            .collect(),
        PickerKind::Resume => state
            .recent_sessions
            .iter()
            .map(|entry| (entry.id.clone(), entry.title.clone()))
            .collect(),
        PickerKind::Help => SLASH_COMMANDS
            .iter()
            .map(|(cmd, desc)| ((*cmd).to_string(), (*desc).to_string()))
            .collect(),
    };
    let title = match kind {
        PickerKind::Agent => translate("agents-title"),
        PickerKind::Model => translate("composer-model"),
        PickerKind::Mode => translate("schema-mode"),
        PickerKind::Resume => translate("sessions-resume"),
        PickerKind::Help => translate("shortcuts-title"),
    };
    let total = items.len();
    let items_key = items.clone();

    rsx! {
        Modal {
            id: Some("start-picker-modal".to_string()),
            width: Val::Percent(64.0),
            border: BorderStyle::Rounded,
            border_color: c.fg_accent,
            bg: c.bg_panel,
            fg: c.fg_primary,
            on_key: move |key: TuiKeyEvent| match key.code {
                TuiKeyCode::Esc => on_close.call(()),
                TuiKeyCode::Up | TuiKeyCode::Char('k') if total > 0 => {
                    on_select.call(selected.saturating_sub(1));
                }
                TuiKeyCode::Down | TuiKeyCode::Char('j') if total > 0 => {
                    on_select.call((selected + 1).min(total - 1));
                }
                TuiKeyCode::Enter => {
                    if let Some((value, _)) = items_key.get(selected) {
                        match kind {
                            PickerKind::Agent => {
                                let _ = send(&StartSelectAgentRequest {
                                    agent_id: value.to_string(),
                                });
                            }
                            PickerKind::Model => {
                                let _ = send(&StartSelectModelRequest {
                                    value: value.to_string(),
                                });
                            }
                            PickerKind::Mode => {
                                let _ = send(&StartSelectModeRequest {
                                    value: value.to_string(),
                                });
                            }
                            PickerKind::Resume => {
                                let _ = send(&StartResumeSessionRequest {
                                    acp_session_id: value.to_string(),
                                });
                            }
                            PickerKind::Help => {}
                        }
                    }
                    on_close.call(());
                }
                _ => {}
            },
            View {
                direction: Direction::Column,
                width: Val::Percent(100.0),
                row_gap: 0,
                Text { text: title, fg: c.fg_accent, bold: true }
                if items.is_empty() {
                    Text { text: translate("common-no-results"), fg: c.fg_muted, dim: true }
                } else {
                    for (index, (id, label)) in items
                        .iter()
                        .enumerate()
                        .skip(selected.saturating_sub(9))
                        .take(10)
                    {
                        View {
                            direction: Direction::Row,
                            column_gap: 1,
                            bg: if index == selected { c.bg_pill } else { Color::Reset },
                            Text {
                                text: if index == selected { format!("▸ {label}") } else { format!("  {label}") },
                                fg: if index == selected { c.fg_accent } else { c.fg_primary },
                                bold: index == selected,
                            }
                            Text { text: id.clone(), fg: c.fg_muted, dim: true }
                        }
                    }
                }
                KeyHint { shortcut: "Esc".to_string(), label: translate("common-close"), key_fg: c.fg_accent, label_fg: c.fg_muted }
            }
        }
    }
}
