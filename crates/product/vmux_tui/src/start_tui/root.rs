#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_tui_dom::prelude::*;
use vmux_ui::hooks::{send, use_theme, use_ui_state};

use super::contract::{
    RunStatusKind, StartCancelTurnRequest, StartClearTranscriptRequest, StartExitRequest,
    StartFileQueryRequest, StartNewSessionRequest, StartPhase, StartResumeSessionRequest,
    StartSelectAgentRequest, StartSelectModeRequest, StartSelectModelRequest,
    StartSubmitPromptRequest, StartTuiUiState,
};
use super::overlays::{
    ApprovalModal, ComposerBar, FilePopover, PickerKind, PickerModal, SLASH_COMMANDS, SlashPopover,
};
use super::transcript::{HeaderBar, TranscriptView, WelcomeHero};

#[component]
pub fn Page() -> Element {
    use_theme();
    let binding = use_ui_state::<StartTuiUiState>();
    let state = binding.state.read().clone();
    let mut draft = use_signal(String::new);
    let mut caret = use_signal(|| 0usize);
    let mut scroll_y = use_signal(|| 0u16);
    let mut expand_tools = use_signal(|| false);
    let mut picker = use_signal(|| None::<PickerKind>);
    let mut picker_index = use_signal(|| 0usize);
    let mut popover_index = use_signal(|| 0usize);
    let mut history_index = use_signal(|| None::<usize>);
    let mut recent_index = use_signal(|| 0usize);

    let current_draft = draft();
    let slash_matches = matching_slash_commands(&current_draft);
    let file_token = active_at_token(&current_draft, caret());
    let show_slash =
        !slash_matches.is_empty() && picker().is_none() && state.pending_approval.is_none();
    let show_files = file_token.is_some()
        && !state.file_suggestions.is_empty()
        && !show_slash
        && picker().is_none()
        && state.pending_approval.is_none();
    let in_welcome = state.phase == StartPhase::Welcome && state.messages.is_empty();

    let state_for_key = state.clone();
    let slash_for_key = slash_matches.clone();
    let state_for_submit = state.clone();
    let slash_for_submit = slash_matches.clone();
    let file_token_submit = file_token.clone();
    let state_for_composer_key = state.clone();

    rsx! {
        View {
            direction: FlexDirection::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            on_key: move |key: TuiKeyEvent| {
                handle_page_key(
                    key,
                    &state_for_key,
                    &slash_for_key,
                    &mut draft,
                    &mut caret,
                    &mut scroll_y,
                    &mut expand_tools,
                    &mut picker,
                    &mut picker_index,
                    &mut popover_index,
                    &mut history_index,
                    &mut recent_index,
                );
            },
            HeaderBar { state: state.clone() }
            if in_welcome {
                WelcomeHero {
                    state: state.clone(),
                    selected_recent: recent_index(),
                }
            } else {
                TranscriptView {
                    state: state.clone(),
                    scroll_y: scroll_y(),
                    expand_tools: expand_tools(),
                    on_wheel: move |wheel: ScrollWheelEvent| {
                        let current = scroll_y();
                        let next = if wheel.delta_y < 0 {
                            current.saturating_sub(wheel.delta_y.unsigned_abs())
                        } else {
                            current.saturating_add(wheel.delta_y as u16)
                        };
                        scroll_y.set(next);
                    },
                }
            }
            ComposerBar {
                value: current_draft.clone(),
                caret: caret(),
                state: state.clone(),
                on_change: move |change: TextChangeEvent| {
                    history_index.set(None);
                    popover_index.set(0);
                    if let Some((_, query)) = active_at_token(&change.value, change.caret) {
                        let _ = send(&StartFileQueryRequest { query });
                    }
                    caret.set(change.caret);
                    draft.set(change.value);
                },
                on_submit: move |submitted: String| {
                    if let Some((start, _)) = file_token_submit.as_ref()
                        && let Some(file) = state_for_submit.file_suggestions.get(popover_index())
                    {
                        let end = caret().min(submitted.len());
                        if *start <= end {
                            let mut updated = submitted.clone();
                            let replacement = format!("@{file} ");
                            updated.replace_range(*start..end, &replacement);
                            caret.set(*start + replacement.len());
                            draft.set(updated);
                            popover_index.set(0);
                            return;
                        }
                    }
                    let trimmed = submitted.trim();
                    if trimmed.starts_with('/') {
                        let effective = if trimmed.contains(' ') {
                            trimmed.to_string()
                        } else if let Some((cmd, _)) = slash_for_submit.get(popover_index()) {
                            cmd.clone()
                        } else {
                            trimmed.to_string()
                        };
                        if execute_slash_command(&effective, &mut picker, &mut picker_index) {
                            draft.set(String::new());
                            caret.set(0);
                            popover_index.set(0);
                            return;
                        }
                    }
                    if !trimmed.is_empty() {
                        let _ = send(&StartSubmitPromptRequest {
                            text: trimmed.to_string(),
                        });
                        draft.set(String::new());
                        caret.set(0);
                        history_index.set(None);
                        popover_index.set(0);
                    }
                },
                on_key: move |key: TuiKeyEvent| {
                    if key.code == TuiKeyCode::Esc {
                        if picker().is_some() {
                            picker.set(None);
                        } else if !draft().is_empty() {
                            draft.set(String::new());
                            caret.set(0);
                        } else if state_for_composer_key.run_status == RunStatusKind::Streaming {
                            let _ = send(&StartCancelTurnRequest);
                        }
                    }
                },
            }
            if show_slash {
                SlashPopover {
                    matches: slash_matches,
                    selected: popover_index(),
                }
            }
            if show_files {
                FilePopover {
                    files: state.file_suggestions.clone(),
                    selected: popover_index(),
                }
            }
            if let Some(approval) = state.pending_approval.clone() {
                ApprovalModal { approval }
            } else if let Some(kind) = picker() {
                PickerModal {
                    kind,
                    state: state.clone(),
                    selected: picker_index(),
                    on_select: move |index| picker_index.set(index),
                    on_close: move |_| picker.set(None),
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_page_key(
    key: TuiKeyEvent,
    state: &StartTuiUiState,
    slash_matches: &[(String, String)],
    draft: &mut Signal<String>,
    caret: &mut Signal<usize>,
    scroll_y: &mut Signal<u16>,
    expand_tools: &mut Signal<bool>,
    picker: &mut Signal<Option<PickerKind>>,
    picker_index: &mut Signal<usize>,
    popover_index: &mut Signal<usize>,
    history_index: &mut Signal<Option<usize>>,
    recent_index: &mut Signal<usize>,
) {
    if key.is_ctrl_c() {
        if state.run_status == RunStatusKind::Streaming || state.phase == StartPhase::Starting {
            let _ = send(&StartCancelTurnRequest);
        } else {
            let _ = send(&StartExitRequest);
        }
        return;
    }
    if key.modifiers.ctrl && matches!(key.code, TuiKeyCode::Char('o' | 'O')) {
        expand_tools.set(!expand_tools());
        return;
    }
    if key.modifiers.ctrl && matches!(key.code, TuiKeyCode::Char('l' | 'L')) {
        let _ = send(&StartClearTranscriptRequest);
        return;
    }
    if key.modifiers.ctrl && matches!(key.code, TuiKeyCode::Char('j' | 'J')) {
        let mut next = draft();
        let pos = caret().min(next.len());
        next.insert(pos, '\n');
        caret.set(pos + 1);
        draft.set(next);
        return;
    }
    if matches!(key.code, TuiKeyCode::BackTab) {
        cycle_mode(state);
        return;
    }
    if key.code == TuiKeyCode::PageUp {
        scroll_y.set(scroll_y().saturating_sub(8));
        return;
    }
    if key.code == TuiKeyCode::PageDown {
        scroll_y.set(scroll_y().saturating_add(8));
        return;
    }
    if handle_popover_key(key, state, slash_matches, draft, caret, popover_index) {
        return;
    }
    handle_navigation_key(
        key,
        state,
        draft,
        caret,
        picker,
        picker_index,
        history_index,
        recent_index,
    );
}

fn handle_popover_key(
    key: TuiKeyEvent,
    state: &StartTuiUiState,
    slash_matches: &[(String, String)],
    draft: &mut Signal<String>,
    caret: &mut Signal<usize>,
    popover_index: &mut Signal<usize>,
) -> bool {
    if !slash_matches.is_empty() {
        match key.code {
            TuiKeyCode::Up => {
                popover_index.set(popover_index().saturating_sub(1));
                return true;
            }
            TuiKeyCode::Down => {
                let next = (popover_index() + 1).min(slash_matches.len().saturating_sub(1));
                popover_index.set(next);
                return true;
            }
            TuiKeyCode::Tab => {
                if let Some((cmd, _)) = slash_matches.get(popover_index()) {
                    let next = format!("{cmd} ");
                    caret.set(next.len());
                    draft.set(next);
                    popover_index.set(0);
                }
                return true;
            }
            _ => {}
        }
    }
    if active_at_token(&draft(), caret()).is_some() && !state.file_suggestions.is_empty() {
        match key.code {
            TuiKeyCode::Up => {
                popover_index.set(popover_index().saturating_sub(1));
                return true;
            }
            TuiKeyCode::Down => {
                let next =
                    (popover_index() + 1).min(state.file_suggestions.len().saturating_sub(1));
                popover_index.set(next);
                return true;
            }
            TuiKeyCode::Tab => {
                if let Some((start, _)) = active_at_token(&draft(), caret())
                    && let Some(file) = state.file_suggestions.get(popover_index())
                {
                    let mut updated = draft();
                    let end = caret().min(updated.len());
                    if start <= end {
                        let replacement = format!("@{file} ");
                        updated.replace_range(start..end, &replacement);
                        caret.set(start + replacement.len());
                        draft.set(updated);
                        popover_index.set(0);
                    }
                }
                return true;
            }
            _ => {}
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn handle_navigation_key(
    key: TuiKeyEvent,
    state: &StartTuiUiState,
    draft: &mut Signal<String>,
    caret: &mut Signal<usize>,
    picker: &mut Signal<Option<PickerKind>>,
    picker_index: &mut Signal<usize>,
    history_index: &mut Signal<Option<usize>>,
    recent_index: &mut Signal<usize>,
) {
    match key.code {
        TuiKeyCode::Up if !state.prompt_history.is_empty() => {
            let next_idx = match history_index() {
                None => state.prompt_history.len() - 1,
                Some(idx) => idx.saturating_sub(1),
            };
            history_index.set(Some(next_idx));
            if let Some(item) = state.prompt_history.get(next_idx) {
                caret.set(item.len());
                draft.set(item.clone());
            }
        }
        TuiKeyCode::Down if history_index().is_some() => {
            let current = history_index().unwrap_or(0);
            if current + 1 >= state.prompt_history.len() {
                history_index.set(None);
                draft.set(String::new());
                caret.set(0);
            } else {
                let next_idx = current + 1;
                history_index.set(Some(next_idx));
                if let Some(item) = state.prompt_history.get(next_idx) {
                    caret.set(item.len());
                    draft.set(item.clone());
                }
            }
        }
        TuiKeyCode::Up if !state.recent_sessions.is_empty() && draft().is_empty() => {
            recent_index.set(recent_index().saturating_sub(1));
        }
        TuiKeyCode::Down if !state.recent_sessions.is_empty() && draft().is_empty() => {
            let max = state.recent_sessions.len().min(6).saturating_sub(1);
            recent_index.set((recent_index() + 1).min(max));
        }
        TuiKeyCode::Char('?') if draft().is_empty() && picker().is_none() => {
            picker_index.set(0);
            picker.set(Some(PickerKind::Help));
        }
        _ => {}
    }
}

fn cycle_mode(state: &StartTuiUiState) {
    if state.modes.is_empty() {
        return;
    }
    let current = state
        .modes
        .iter()
        .position(|mode| mode.value == state.selected_mode)
        .unwrap_or(0);
    let next = (current + 1) % state.modes.len();
    let _ = send(&StartSelectModeRequest {
        value: state.modes[next].value.clone(),
    });
}

fn matching_slash_commands(draft: &str) -> Vec<(String, String)> {
    let trimmed = draft.trim_start();
    if !trimmed.starts_with('/') || trimmed.contains(' ') {
        return Vec::new();
    }
    let needle = trimmed.to_ascii_lowercase();
    SLASH_COMMANDS
        .iter()
        .filter(|(cmd, _)| cmd.starts_with(&needle))
        .map(|(cmd, desc)| ((*cmd).to_string(), (*desc).to_string()))
        .collect()
}

fn active_at_token(value: &str, caret: usize) -> Option<(usize, String)> {
    let prefix = value.get(..caret.min(value.len()))?;
    let at_index = prefix.rfind('@')?;
    if at_index > 0 {
        let prev = prefix[..at_index].chars().next_back()?;
        if !prev.is_whitespace() {
            return None;
        }
    }
    let query = &prefix[at_index + 1..];
    if query.chars().any(char::is_whitespace) {
        return None;
    }
    Some((at_index, query.to_string()))
}

fn execute_slash_command(
    raw: &str,
    picker: &mut Signal<Option<PickerKind>>,
    picker_index: &mut Signal<usize>,
) -> bool {
    let mut parts = raw.trim().splitn(2, char::is_whitespace);
    let command = parts.next().unwrap_or_default().to_ascii_lowercase();
    let argument = parts
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    match command.as_str() {
        "/agent" => {
            if let Some(agent_id) = argument {
                let _ = send(&StartSelectAgentRequest {
                    agent_id: agent_id.to_string(),
                });
            } else {
                picker_index.set(0);
                picker.set(Some(PickerKind::Agent));
            }
            true
        }
        "/model" => {
            if let Some(model) = argument {
                let _ = send(&StartSelectModelRequest {
                    value: model.to_string(),
                });
            } else {
                picker_index.set(0);
                picker.set(Some(PickerKind::Model));
            }
            true
        }
        "/mode" => {
            if let Some(mode) = argument {
                let _ = send(&StartSelectModeRequest {
                    value: mode.to_string(),
                });
            } else {
                picker_index.set(0);
                picker.set(Some(PickerKind::Mode));
            }
            true
        }
        "/resume" => {
            if let Some(sid) = argument {
                let _ = send(&StartResumeSessionRequest {
                    acp_session_id: sid.to_string(),
                });
            } else {
                picker_index.set(0);
                picker.set(Some(PickerKind::Resume));
            }
            true
        }
        "/new" => {
            let _ = send(&StartNewSessionRequest);
            true
        }
        "/clear" => {
            let _ = send(&StartClearTranscriptRequest);
            true
        }
        "/help" => {
            picker_index.set(0);
            picker.set(Some(PickerKind::Help));
            true
        }
        "/exit" | "/quit" => {
            let _ = send(&StartExitRequest);
            true
        }
        _ => false,
    }
}
