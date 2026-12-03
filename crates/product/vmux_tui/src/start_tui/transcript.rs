#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_tui_dom::prelude::*;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use super::contract::{
    RunStatusKind, StartPhase, StartResumeSessionRequest, StartSelectAgentRequest, StartTuiUiState,
    TranscriptEntry, TranscriptKind,
};

const BG_SURFACE: Color = Color::Rgb(24, 24, 37);
const BG_PANEL: Color = Color::Rgb(30, 30, 46);
const BG_PILL: Color = Color::Rgb(49, 50, 68);
const BORDER_MUTED: Color = Color::Rgb(69, 71, 90);
const FG_PRIMARY: Color = Color::Rgb(205, 214, 244);
const FG_MUTED: Color = Color::Rgb(147, 153, 178);
const FG_ACCENT: Color = Color::Rgb(137, 180, 250);
const FG_GREEN: Color = Color::Rgb(166, 227, 161);
const FG_YELLOW: Color = Color::Rgb(249, 226, 175);
const FG_RED: Color = Color::Rgb(243, 139, 168);

#[component]
pub fn HeaderBar(state: StartTuiUiState) -> Element {
    let agent_label = state
        .agents
        .iter()
        .find(|agent| agent.id == state.selected_agent_id)
        .map(|agent| agent.name.clone())
        .unwrap_or_else(|| state.selected_agent_id.clone());
    let (status_label, status_fg) = match state.run_status {
        RunStatusKind::Idle => (translate("session-runtime-idle"), FG_GREEN),
        RunStatusKind::Streaming => (translate("session-runtime-streaming"), FG_ACCENT),
        RunStatusKind::Interrupted => (translate("common-stop"), FG_YELLOW),
        RunStatusKind::Errored => (translate("session-runtime-errored"), FG_RED),
    };
    let branch_text = state
        .workspace
        .git_branch
        .as_ref()
        .map(|branch| format!("git:{branch}"));
    let model_text = (!state.selected_model.is_empty()).then(|| state.selected_model.clone());
    let mode_text = (!state.selected_mode.is_empty()).then(|| state.selected_mode.clone());
    let title = if state.session_title.is_empty() {
        format!("vmux {}", translate("start-title").to_ascii_lowercase())
    } else {
        state.session_title.clone()
    };

    rsx! {
        View {
            direction: FlexDirection::Row,
            width: Val::Percent(100.0),
            height: Val::Px(1.0),
            column_gap: 1,
            bg: BG_SURFACE,
            fg: FG_PRIMARY,
            Badge { label: title, fg: Color::Rgb(17, 17, 27), bg: FG_ACCENT, bold: true }
            Badge { label: agent_label, fg: FG_PRIMARY, bg: BG_PILL, bold: true }
            if let Some(model) = model_text {
                Badge { label: model, fg: FG_YELLOW, bg: BG_PILL, bold: false }
            }
            if let Some(mode) = mode_text {
                Badge { label: mode, fg: FG_GREEN, bg: BG_PILL, bold: false }
            }
            if let Some(branch) = branch_text {
                Text { text: branch, fg: FG_GREEN }
            }
            Text { text: state.workspace.path.clone(), fg: FG_MUTED, flex_grow: 1.0 }
            Text { text: status_label, fg: status_fg, bold: true }
        }
    }
}

#[component]
pub fn WelcomeHero(state: StartTuiUiState, selected_recent: usize) -> Element {
    let tagline = translate("start-tagline");
    let agents_label = translate("agents-title");
    let sessions_label = translate("sessions-title");
    let empty_sessions = translate("sessions-empty");
    let resume_label = translate("sessions-resume");
    let error_banner = state.error_message.clone();

    rsx! {
        ScrollView {
            width: Val::Percent(100.0),
            flex_grow: 1.0,
            bg: BG_PANEL,
            fg: FG_PRIMARY,
            View {
                direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                padding: EdgeInsets::xy(2, 1),
                row_gap: 1,
                View {
                    direction: FlexDirection::Column,
                    border: BorderStyle::Rounded,
                    border_color: FG_ACCENT,
                    padding: EdgeInsets::xy(2, 1),
                    bg: BG_SURFACE,
                    Text { text: "VMUX START · ACP", fg: FG_ACCENT, bold: true }
                    Text { text: tagline, fg: FG_PRIMARY }
                    Text { text: state.workspace.path.clone(), fg: FG_MUTED }
                }
                if let Some(error) = error_banner {
                    View {
                        border: BorderStyle::Single,
                        border_color: FG_RED,
                        padding: EdgeInsets::xy(1, 0),
                        Text { text: error, fg: FG_RED, wrap: TextWrap::Wrap }
                    }
                }
                View {
                    direction: FlexDirection::Row,
                    column_gap: 1,
                    Text { text: format!("{agents_label}:"), fg: FG_MUTED, bold: true }
                    for agent in state.agents.iter() {
                        {
                            let selected = agent.id == state.selected_agent_id;
                            let id = agent.id.clone();
                            let label = if agent.installed {
                                format!("● {}", agent.name)
                            } else {
                                format!("○ {}", agent.name)
                            };
                            let fg = if selected {
                                Color::Rgb(17, 17, 27)
                            } else if agent.installed {
                                FG_PRIMARY
                            } else {
                                FG_MUTED
                            };
                            let bg = if selected { FG_ACCENT } else { BG_PILL };
                            rsx! {
                                View {
                                    on_mouse: move |event: TuiMouseEvent| {
                                        if matches!(event.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                            let _ = send(&StartSelectAgentRequest {
                                                agent_id: id.clone(),
                                            });
                                        }
                                    },
                                    Badge { label, fg, bg, bold: selected }
                                }
                            }
                        }
                    }
                }
                View {
                    direction: FlexDirection::Column,
                    row_gap: 0,
                    Text {
                        text: format!("{sessions_label} ({resume_label}):"),
                        fg: FG_MUTED,
                        bold: true,
                    }
                    if state.recent_sessions.is_empty() {
                        Text { text: format!("  {empty_sessions}"), fg: FG_MUTED, dim: true }
                    } else {
                        for (index, entry) in state.recent_sessions.iter().take(6).enumerate() {
                            {
                                let active = index == selected_recent;
                                let sid = entry.id.clone();
                                let prefix = if active { "▸" } else { " " };
                                let line = format!(
                                    "{prefix} {}  {}",
                                    entry.title, entry.updated_at
                                );
                                rsx! {
                                    View {
                                        bg: if active { BG_PILL } else { Color::Reset },
                                        on_mouse: move |event: TuiMouseEvent| {
                                            if matches!(event.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                                let _ = send(&StartResumeSessionRequest {
                                                    acp_session_id: sid.clone(),
                                                });
                                            }
                                        },
                                        Text {
                                            text: line,
                                            fg: if active { FG_ACCENT } else { FG_PRIMARY },
                                            bold: active,
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                View {
                    direction: FlexDirection::Row,
                    column_gap: 2,
                    KeyHint { shortcut: "/agent".to_string(), label: translate("team-agent"), key_fg: FG_ACCENT, label_fg: FG_MUTED }
                    KeyHint { shortcut: "/model".to_string(), label: translate("composer-model"), key_fg: FG_ACCENT, label_fg: FG_MUTED }
                    KeyHint { shortcut: "/resume".to_string(), label: translate("sessions-resume"), key_fg: FG_ACCENT, label_fg: FG_MUTED }
                    KeyHint { shortcut: "/help".to_string(), label: translate("shortcuts-title"), key_fg: FG_ACCENT, label_fg: FG_MUTED }
                }
            }
        }
    }
}

#[component]
pub fn TranscriptView(
    state: StartTuiUiState,
    scroll_y: u16,
    expand_tools: bool,
    on_wheel: EventHandler<ScrollWheelEvent>,
) -> Element {
    let streaming =
        state.phase == StartPhase::Starting || state.run_status == RunStatusKind::Streaming;
    let delta = state.streaming_delta.clone();
    let error_banner = state.error_message.clone();

    rsx! {
        ScrollView {
            width: Val::Percent(100.0),
            flex_grow: 1.0,
            scroll_y,
            bg: BG_PANEL,
            fg: FG_PRIMARY,
            on_wheel,
            View {
                direction: FlexDirection::Column,
                width: Val::Percent(100.0),
                padding: EdgeInsets::xy(2, 1),
                row_gap: 1,
                for entry in state.messages.iter() {
                    TranscriptRow { entry: entry.clone(), expand_tools }
                }
                if !delta.is_empty() {
                    View {
                        direction: FlexDirection::Column,
                        Text { text: translate("team-agent"), fg: FG_ACCENT, bold: true }
                        Text { text: delta, fg: FG_PRIMARY, wrap: TextWrap::Wrap }
                    }
                }
                if streaming {
                    View {
                        width: Val::Percent(100.0),
                        height: Val::Px(2.0),
                        MatrixRain { height: Val::Px(2.0), fg: FG_GREEN }
                    }
                }
                if let Some(error) = error_banner {
                    View {
                        border: BorderStyle::Single,
                        border_color: FG_RED,
                        padding: EdgeInsets::xy(1, 0),
                        Text { text: error, fg: FG_RED, wrap: TextWrap::Wrap }
                    }
                }
            }
        }
    }
}

#[component]
fn TranscriptRow(entry: TranscriptEntry, expand_tools: bool) -> Element {
    match entry.kind {
        TranscriptKind::User => rsx! {
            View {
                direction: FlexDirection::Row,
                column_gap: 1,
                bg: BG_SURFACE,
                padding: EdgeInsets::xy(1, 0),
                Text { text: "❯".to_string(), fg: FG_ACCENT, bold: true }
                Text { text: entry.body, fg: FG_PRIMARY, bold: true, wrap: TextWrap::Wrap, flex_grow: 1.0 }
            }
        },
        TranscriptKind::Assistant => rsx! {
            View {
                direction: FlexDirection::Column,
                Text { text: entry.body, fg: FG_PRIMARY, wrap: TextWrap::Wrap }
            }
        },
        TranscriptKind::Thinking => rsx! {
            View {
                direction: FlexDirection::Column,
                padding: EdgeInsets::xy(1, 0),
                Text {
                    text: if expand_tools {
                        format!("⋯ {}", entry.body)
                    } else {
                        format!("⋯ {} ({} chars)", entry.title, entry.body.len())
                    },
                    fg: FG_MUTED,
                    dim: true,
                    italic: true,
                    wrap: TextWrap::Wrap,
                }
            }
        },
        TranscriptKind::ToolUse => rsx! {
            View {
                direction: FlexDirection::Column,
                border: BorderStyle::Rounded,
                border_color: BORDER_MUTED,
                padding: EdgeInsets::xy(1, 0),
                bg: BG_SURFACE,
                Text { text: format!("⚙ {}", entry.title), fg: FG_YELLOW, bold: true }
                if expand_tools && !entry.body.is_empty() {
                    Text { text: entry.body, fg: FG_MUTED, wrap: TextWrap::Wrap }
                }
            }
        },
        TranscriptKind::ToolResult => {
            let line = if expand_tools {
                format!("↳ {}: {}", translate("common-output"), entry.body)
            } else {
                let first = entry.body.lines().next().unwrap_or_default();
                format!("↳ {}: {first}", translate("common-output"))
            };
            rsx! {
                View {
                    direction: FlexDirection::Column,
                    padding: EdgeInsets::xy(1, 0),
                    Text {
                        text: line,
                        fg: if entry.is_error { FG_RED } else { FG_GREEN },
                        dim: !entry.is_error,
                        wrap: TextWrap::Wrap,
                    }
                }
            }
        }
        TranscriptKind::Diff => rsx! {
            View {
                direction: FlexDirection::Column,
                border: BorderStyle::Single,
                border_color: FG_ACCENT,
                padding: EdgeInsets::xy(1, 0),
                bg: BG_SURFACE,
                Text { text: format!("± {}", entry.title), fg: FG_ACCENT, bold: true }
                Text { text: entry.body, fg: FG_PRIMARY, wrap: TextWrap::Wrap }
            }
        },
        TranscriptKind::Plan => rsx! {
            View {
                direction: FlexDirection::Column,
                border: BorderStyle::Rounded,
                border_color: FG_GREEN,
                padding: EdgeInsets::xy(1, 0),
                Text { text: entry.title, fg: FG_GREEN, bold: true }
                Text { text: entry.body, fg: FG_PRIMARY, wrap: TextWrap::Wrap }
            }
        },
        TranscriptKind::Error => rsx! {
            View {
                border: BorderStyle::Single,
                border_color: FG_RED,
                padding: EdgeInsets::xy(1, 0),
                Text { text: entry.body, fg: FG_RED, wrap: TextWrap::Wrap }
            }
        },
    }
}
