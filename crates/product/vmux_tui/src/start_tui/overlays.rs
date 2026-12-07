#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::protocol::ApprovalDecision;
use vmux_tui_dom::prelude::*;
use vmux_ui::hooks::send;
use vmux_ui::i18n::{TranslationValue, translate, translate_with};

use super::contract::{
    PendingApproval, RunStatusKind, StartApproveToolRequest, StartResumeSessionRequest,
    StartSelectAgentRequest, StartSelectModeRequest, StartSelectModelRequest, StartTuiUiState,
};

const BG_SURFACE: Color = Color::Rgb(24, 24, 37);
const BG_MODAL: Color = Color::Rgb(30, 30, 46);
const BG_ACTIVE: Color = Color::Rgb(49, 50, 68);
const BORDER_ACCENT: Color = Color::Rgb(137, 180, 250);
const BORDER_WARN: Color = Color::Rgb(249, 226, 175);
const FG_PRIMARY: Color = Color::Rgb(205, 214, 244);
const FG_MUTED: Color = Color::Rgb(147, 153, 178);
const FG_ACCENT: Color = Color::Rgb(137, 180, 250);
const FG_GREEN: Color = Color::Rgb(166, 227, 161);
const FG_RED: Color = Color::Rgb(243, 139, 168);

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
    state: StartTuiUiState,
    on_change: EventHandler<TextChangeEvent>,
    on_submit: EventHandler<String>,
    on_key: EventHandler<TuiKeyEvent>,
) -> Element {
    let streaming = state.run_status == RunStatusKind::Streaming;
    let ctrl_c_label = if streaming {
        translate("common-stop")
    } else {
        translate("common-close")
    };
    let placeholder = format!("{} (/, @)", translate("agent-prompt"));

    rsx! {
        View {
            direction: FlexDirection::Column,
            width: Val::Percent(100.0),
            bg: BG_SURFACE,
            Rule { fg: Color::Rgb(69, 71, 90) }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                padding: EdgeInsets::xy(1, 0),
                column_gap: 1,
                Text { text: "❯".to_string(), fg: FG_ACCENT, bold: true }
                TextInput {
                    id: Some("start-composer".to_string()),
                    value,
                    caret: Some(caret),
                    placeholder,
                    focused: true,
                    width: Val::Percent(100.0),
                    height: Val::Px(1.0),
                    fg: FG_PRIMARY,
                    bg: BG_SURFACE,
                    on_change,
                    on_submit,
                    on_key,
                }
            }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                padding: EdgeInsets::xy(1, 0),
                column_gap: 2,
                KeyHint { shortcut: "Enter".to_string(), label: translate("mobile-chat-send"), key_fg: FG_ACCENT, label_fg: FG_MUTED }
                KeyHint { shortcut: "S-Tab".to_string(), label: translate("schema-mode"), key_fg: FG_ACCENT, label_fg: FG_MUTED }
                KeyHint { shortcut: "Ctrl+O".to_string(), label: translate("common-expand"), key_fg: FG_ACCENT, label_fg: FG_MUTED }
                KeyHint { shortcut: "Ctrl+C".to_string(), label: ctrl_c_label, key_fg: FG_ACCENT, label_fg: FG_MUTED }
            }
        }
    }
}

#[component]
pub fn SlashPopover(matches: Vec<(String, String)>, selected: usize) -> Element {
    let height = (matches.len().min(8) as f32) + 2.0;
    rsx! {
        Popover {
            left: Val::Px(2.0),
            top: Val::Percent(52.0),
            width: Val::Px(44.0),
            height: Val::Px(height),
            border: BorderStyle::Rounded,
            border_color: BORDER_ACCENT,
            bg: BG_MODAL,
            fg: FG_PRIMARY,
            View {
                direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                for (index, (cmd, desc)) in matches.iter().take(8).enumerate() {
                    View {
                        direction: FlexDirection::Row,
                        column_gap: 1,
                        bg: if index == selected { BG_ACTIVE } else { Color::Reset },
                        Text { text: cmd.clone(), fg: FG_ACCENT, bold: index == selected }
                        Text { text: desc.clone(), fg: FG_MUTED }
                    }
                }
            }
        }
    }
}

#[component]
pub fn FilePopover(files: Vec<String>, selected: usize) -> Element {
    let height = (files.len().min(8) as f32) + 2.0;
    rsx! {
        Popover {
            left: Val::Px(2.0),
            top: Val::Percent(52.0),
            width: Val::Px(56.0),
            height: Val::Px(height),
            border: BorderStyle::Rounded,
            border_color: FG_GREEN,
            bg: BG_MODAL,
            fg: FG_PRIMARY,
            View {
                direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                for (index, file) in files.iter().take(8).enumerate() {
                    View {
                        bg: if index == selected { BG_ACTIVE } else { Color::Reset },
                        Text {
                            text: format!("@{file}"),
                            fg: if index == selected { FG_GREEN } else { FG_PRIMARY },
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
            border_color: BORDER_WARN,
            bg: BG_MODAL,
            fg: FG_PRIMARY,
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
                direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                row_gap: 1,
                Text { text: title, fg: BORDER_WARN, bold: true }
                if !approval.args_preview.is_empty() {
                    Text { text: approval.args_preview, fg: FG_MUTED, wrap: TextWrap::Wrap }
                }
                View {
                    direction: FlexDirection::Row,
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
                        KeyHint { shortcut: "y".to_string(), label: translate("agent-allow"), key_fg: FG_GREEN, label_fg: FG_PRIMARY }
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
                        KeyHint { shortcut: "a".to_string(), label: translate("agent-allow-always"), key_fg: FG_ACCENT, label_fg: FG_PRIMARY }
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
                        KeyHint { shortcut: "n".to_string(), label: translate("agent-deny"), key_fg: FG_RED, label_fg: FG_PRIMARY }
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
            border_color: BORDER_ACCENT,
            bg: BG_MODAL,
            fg: FG_PRIMARY,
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
                        kind.apply_selection(value);
                    }
                    on_close.call(());
                }
                _ => {}
            },
            View {
                direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                row_gap: 0,
                Text { text: title, fg: FG_ACCENT, bold: true }
                if items.is_empty() {
                    Text { text: translate("common-no-results"), fg: FG_MUTED, dim: true }
                } else {
                    for (index, (id, label)) in items.iter().take(10).enumerate() {
                        View {
                            direction: FlexDirection::Row,
                            column_gap: 1,
                            bg: if index == selected { BG_ACTIVE } else { Color::Reset },
                            Text {
                                text: if index == selected { format!("▸ {label}") } else { format!("  {label}") },
                                fg: if index == selected { FG_ACCENT } else { FG_PRIMARY },
                                bold: index == selected,
                            }
                            Text { text: id.clone(), fg: FG_MUTED, dim: true }
                        }
                    }
                }
                KeyHint { shortcut: "Esc".to_string(), label: translate("common-close"), key_fg: FG_ACCENT, label_fg: FG_MUTED }
            }
        }
    }
}

impl PickerKind {
    fn apply_selection(self, value: &str) {
        match self {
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
}
