#![allow(non_snake_case)]

use std::path::Path;

use dioxus::prelude::*;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::tui::prelude::*;
use vmux_ui::tui::{Palette, Rgb};

use super::contract::{
    RunStatusKind, StartPhase, StartResumeSessionRequest, StartSelectAgentRequest, StartTuiUiState,
    TranscriptEntry, TranscriptKind,
};

#[derive(Clone, Copy)]
pub(super) struct StartColors {
    pub(super) bg_surface: Color,
    pub(super) bg_panel: Color,
    pub(super) bg_pill: Color,
    pub(super) border_muted: Color,
    pub(super) fg_primary: Color,
    pub(super) fg_muted: Color,
    pub(super) fg_accent: Color,
    pub(super) fg_green: Color,
    pub(super) fg_yellow: Color,
    pub(super) fg_red: Color,
    pub(super) badge_fg: Color,
}

impl From<Palette> for StartColors {
    fn from(p: Palette) -> Self {
        Self {
            bg_surface: Color::from(p.header),
            bg_panel: Color::from(p.bg),
            bg_pill: Color::from(p.surface),
            border_muted: Color::from(Rgb::from((p.bg, p.fg, 25, 100))),
            fg_primary: Color::from(p.fg),
            fg_muted: Color::from(p.muted),
            fg_accent: Color::from(p.primary),
            fg_green: Color::from(p.green),
            fg_yellow: Color::from(p.gold),
            fg_red: Color::from(p.red),
            badge_fg: if bool::from(p) {
                Color::Rgb(255, 255, 255)
            } else {
                Color::from(p.bg)
            },
        }
    }
}

impl Default for StartColors {
    fn default() -> Self {
        Self::from(use_tui_palette())
    }
}

struct WorkspacePathLabel<'a>(&'a str);

impl From<WorkspacePathLabel<'_>> for String {
    fn from(label: WorkspacePathLabel<'_>) -> Self {
        let raw = label.0.trim();
        if raw.is_empty() {
            return String::new();
        }
        if raw.starts_with("/tmp/")
            || raw.starts_with("/private/tmp/")
            || raw.starts_with("/var/folders/")
        {
            return Path::new(raw)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(raw)
                .to_string();
        }
        if let Some(home) = vmux_path::UserHome::try_from(())
            .ok()
            .and_then(|home| home.as_path().to_str().map(str::to_owned))
            && let Some(rest) = raw.strip_prefix(&home)
        {
            if rest.is_empty() {
                return "~".to_string();
            }
            if rest.starts_with('/') {
                return format!("~{rest}");
            }
        }
        raw.to_string()
    }
}

#[component]
pub fn HeaderBar(state: StartTuiUiState) -> Element {
    let c = StartColors::default();
    let agent_label = state
        .agents
        .iter()
        .find(|agent| agent.id == state.selected_agent_id)
        .map(|agent| agent.name.clone())
        .unwrap_or_else(|| state.selected_agent_id.clone());
    let (status_label, status_fg) = match state.run_status {
        RunStatusKind::Idle => (translate("session-runtime-idle"), c.fg_green),
        RunStatusKind::Streaming => (translate("session-runtime-streaming"), c.fg_accent),
        RunStatusKind::Interrupted => (translate("common-stop"), c.fg_yellow),
        RunStatusKind::Errored => (translate("session-runtime-errored"), c.fg_red),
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
    let workspace_label = String::from(WorkspacePathLabel(&state.workspace.path));

    rsx! {
        View {
            direction: Direction::Row,
            width: Val::Percent(100.0),
            height: Val::Px(1.0),
            column_gap: 1,
            bg: c.bg_surface,
            fg: c.fg_primary,
            Badge { label: title, fg: c.badge_fg, bg: c.fg_accent, bold: true }
            Badge { label: agent_label, fg: c.fg_primary, bg: c.bg_pill, bold: true }
            if let Some(model) = model_text {
                Badge { label: model, fg: c.fg_yellow, bg: c.bg_pill, bold: false }
            }
            if let Some(mode) = mode_text {
                Badge { label: mode, fg: c.fg_green, bg: c.bg_pill, bold: false }
            }
            if let Some(branch) = branch_text {
                Text { text: branch, fg: c.fg_green }
            }
            Text { text: workspace_label, fg: c.fg_muted, flex_grow: 1.0 }
            Text { text: status_label, fg: status_fg, bold: true }
        }
    }
}

#[component]
pub fn WelcomeHero(state: StartTuiUiState, selected_recent: usize) -> Element {
    let c = StartColors::default();
    let tagline = translate("start-tagline");
    let agents_label = translate("agents-title");
    let sessions_label = translate("sessions-title");
    let empty_sessions = translate("sessions-empty");
    let resume_label = translate("sessions-resume");
    let error_banner = state.error_message.clone();
    let workspace_label = String::from(WorkspacePathLabel(&state.workspace.path));

    rsx! {
        ScrollView {
            width: Val::Percent(100.0),
            flex_grow: 1.0,
            bg: c.bg_panel,
            fg: c.fg_primary,
            View {
                direction: Direction::Column,
                width: Val::Percent(100.0),
                padding: EdgeInsets::from((1, 1)),
                row_gap: 1,
                View {
                    direction: Direction::Column,
                    width: Val::Percent(100.0),
                    border: BorderStyle::Rounded,
                    border_color: c.fg_accent,
                    padding: EdgeInsets::from((1, 0)),
                    bg: c.bg_surface,
                    Text { text: "VMUX START · ACP", fg: c.fg_accent, bold: true }
                    Text { text: tagline, fg: c.fg_primary, wrap: TextWrap::Wrap }
                    Text { text: workspace_label, fg: c.fg_muted }
                }
                if let Some(error) = error_banner {
                    View {
                        width: Val::Percent(100.0),
                        border: BorderStyle::Single,
                        border_color: c.fg_red,
                        padding: EdgeInsets::from((1, 0)),
                        Text { text: error, fg: c.fg_red, wrap: TextWrap::Wrap }
                    }
                }
                View {
                    direction: Direction::Row,
                    column_gap: 1,
                    Text { text: format!("{agents_label}:"), fg: c.fg_muted, bold: true }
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
                                c.badge_fg
                            } else if agent.installed {
                                c.fg_primary
                            } else {
                                c.fg_muted
                            };
                            let bg = if selected { c.fg_accent } else { c.bg_pill };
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
                    direction: Direction::Column,
                    row_gap: 0,
                    Text {
                        text: format!("{sessions_label} ({resume_label}):"),
                        fg: c.fg_muted,
                        bold: true,
                    }
                    if state.recent_sessions.is_empty() {
                        Text { text: format!("  {empty_sessions}"), fg: c.fg_muted, dim: true }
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
                                        bg: if active { c.bg_pill } else { Color::Reset },
                                        on_mouse: move |event: TuiMouseEvent| {
                                            if matches!(event.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                                                let _ = send(&StartResumeSessionRequest {
                                                    acp_session_id: sid.clone(),
                                                });
                                            }
                                        },
                                        Text {
                                            text: line,
                                            fg: if active { c.fg_accent } else { c.fg_primary },
                                            bold: active,
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                View {
                    direction: Direction::Row,
                    column_gap: 1,
                    KeyHint { shortcut: "/agent".to_string(), label: translate("team-agent"), key_fg: c.fg_accent, label_fg: c.fg_muted }
                    KeyHint { shortcut: "/model".to_string(), label: translate("composer-model"), key_fg: c.fg_accent, label_fg: c.fg_muted }
                    KeyHint { shortcut: "/resume".to_string(), label: translate("sessions-resume"), key_fg: c.fg_accent, label_fg: c.fg_muted }
                    KeyHint { shortcut: "/help".to_string(), label: translate("shortcuts-title"), key_fg: c.fg_accent, label_fg: c.fg_muted }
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
    let c = StartColors::default();
    let streaming =
        state.phase == StartPhase::Starting || state.run_status == RunStatusKind::Streaming;
    let delta = state.streaming_delta.clone();
    let error_banner = state.error_message.clone();

    rsx! {
        ScrollView {
            width: Val::Percent(100.0),
            flex_grow: 1.0,
            scroll_y,
            bg: c.bg_panel,
            fg: c.fg_primary,
            on_wheel,
            View {
                direction: Direction::Column,
                width: Val::Percent(100.0),
                padding: EdgeInsets::from((1, 1)),
                row_gap: 1,
                for entry in state.messages.iter() {
                    TranscriptRow { entry: entry.clone(), expand_tools }
                }
                if !delta.is_empty() {
                    View {
                        direction: Direction::Column,
                        Text { text: translate("team-agent"), fg: c.fg_accent, bold: true }
                        Text { text: delta, fg: c.fg_primary, wrap: TextWrap::Wrap }
                    }
                }
                if streaming {
                    View {
                        width: Val::Percent(100.0),
                        height: Val::Px(2.0),
                        MatrixRain { height: Val::Px(2.0), fg: c.fg_green }
                    }
                }
                if let Some(error) = error_banner {
                    View {
                        border: BorderStyle::Single,
                        border_color: c.fg_red,
                        padding: EdgeInsets::from((1, 0)),
                        Text { text: error, fg: c.fg_red, wrap: TextWrap::Wrap }
                    }
                }
            }
        }
    }
}

#[component]
fn TranscriptRow(entry: TranscriptEntry, expand_tools: bool) -> Element {
    let c = StartColors::default();
    match entry.kind {
        TranscriptKind::User => rsx! {
            View {
                direction: Direction::Row,
                column_gap: 1,
                bg: c.bg_surface,
                padding: EdgeInsets::from((1, 0)),
                Text { text: "❯".to_string(), fg: c.fg_accent, bold: true }
                Text { text: entry.body, fg: c.fg_primary, bold: true, wrap: TextWrap::Wrap, flex_grow: 1.0 }
            }
        },
        TranscriptKind::Assistant => rsx! {
            View {
                direction: Direction::Column,
                Text { text: entry.body, fg: c.fg_primary, wrap: TextWrap::Wrap }
            }
        },
        TranscriptKind::Thinking => rsx! {
            View {
                direction: Direction::Column,
                padding: EdgeInsets::from((1, 0)),
                Text {
                    text: if expand_tools {
                        format!("⋯ {}", entry.body)
                    } else {
                        format!("⋯ {} ({} chars)", entry.title, entry.body.len())
                    },
                    fg: c.fg_muted,
                    dim: true,
                    italic: true,
                    wrap: TextWrap::Wrap,
                }
            }
        },
        TranscriptKind::ToolUse => rsx! {
            View {
                direction: Direction::Column,
                border: BorderStyle::Rounded,
                border_color: c.border_muted,
                padding: EdgeInsets::from((1, 0)),
                bg: c.bg_surface,
                Text { text: format!("⚙ {}", entry.title), fg: c.fg_yellow, bold: true }
                if expand_tools && !entry.body.is_empty() {
                    Text { text: entry.body, fg: c.fg_muted, wrap: TextWrap::Wrap }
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
                    direction: Direction::Column,
                    padding: EdgeInsets::from((1, 0)),
                    Text {
                        text: line,
                        fg: if entry.is_error { c.fg_red } else { c.fg_green },
                        dim: !entry.is_error,
                        wrap: TextWrap::Wrap,
                    }
                }
            }
        }
        TranscriptKind::Diff => rsx! {
            View {
                direction: Direction::Column,
                border: BorderStyle::Single,
                border_color: c.fg_accent,
                padding: EdgeInsets::from((1, 0)),
                bg: c.bg_surface,
                Text { text: format!("± {}", entry.title), fg: c.fg_accent, bold: true }
                Text { text: entry.body, fg: c.fg_primary, wrap: TextWrap::Wrap }
            }
        },
        TranscriptKind::Plan => rsx! {
            View {
                direction: Direction::Column,
                border: BorderStyle::Rounded,
                border_color: c.fg_green,
                padding: EdgeInsets::from((1, 0)),
                Text { text: entry.title, fg: c.fg_green, bold: true }
                Text { text: entry.body, fg: c.fg_primary, wrap: TextWrap::Wrap }
            }
        },
        TranscriptKind::Error => rsx! {
            View {
                border: BorderStyle::Single,
                border_color: c.fg_red,
                padding: EdgeInsets::from((1, 0)),
                Text { text: entry.body, fg: c.fg_red, wrap: TextWrap::Wrap }
            }
        },
    }
}
