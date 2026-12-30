#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::tui::prelude::*;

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
    let slash_matches = Vec::<(String, String)>::from(StartDraft(&current_draft, 0));
    let file_token = <(usize, String)>::try_from(StartDraft(&current_draft, caret())).ok();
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
    let state_for_change = state.clone();
    let state_for_submit = state.clone();
    let slash_for_submit = slash_matches.clone();
    let state_for_composer_key = state.clone();

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            on_key: move |key: TuiKeyEvent| {
                () = <()>::from(StartPageKeys(
                    &state_for_key,
                    key,
                    slash_for_key.as_slice(),
                    (&mut draft, &mut caret),
                    (&mut scroll_y, &mut expand_tools),
                    (&mut popover_index, &mut history_index, &mut recent_index),
                ));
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
                focused: picker().is_none() && state.pending_approval.is_none(),
                state: state.clone(),
                on_change: move |change: TextChangeEvent| {
                    if draft().is_empty()
                        && picker().is_none()
                        && state_for_change.pending_approval.is_none()
                        && change.value == "?"
                    {
                        picker_index.set(0);
                        picker.set(Some(PickerKind::Help));
                        return;
                    }
                    history_index.set(None);
                    popover_index.set(0);
                    if let Ok((_, query)) =
                        <(usize, String)>::try_from(StartDraft(&change.value, change.caret))
                    {
                        let _ = send(&StartFileQueryRequest { query });
                    }
                    caret.set(change.caret);
                    draft.set(change.value);
                },
                on_submit: move |submitted: String| {
                    let end = submitted.floor_char_boundary(caret().min(submitted.len()));
                    if let Ok((start, _)) = <(usize, String)>::try_from(StartDraft(&submitted, end))
                        && let Some(file) = state_for_submit.file_suggestions.get(popover_index())
                        && start <= end
                    {
                        let mut updated = submitted.clone();
                        let replacement = format!("@{file} ");
                        updated.replace_range(start..end, &replacement);
                        caret.set(start + replacement.len());
                        draft.set(updated);
                        popover_index.set(0);
                        return;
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
                        if bool::from(SlashCommand(&effective, &mut picker, &mut picker_index)) {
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

struct StartPageKeys<'a>(
    &'a StartTuiUiState,
    TuiKeyEvent,
    &'a [(String, String)],
    (&'a mut Signal<String>, &'a mut Signal<usize>),
    (&'a mut Signal<u16>, &'a mut Signal<bool>),
    (
        &'a mut Signal<usize>,
        &'a mut Signal<Option<usize>>,
        &'a mut Signal<usize>,
    ),
);

impl From<StartPageKeys<'_>> for () {
    fn from(
        StartPageKeys(
            state,
            key,
            slash_matches,
            (draft, caret),
            (scroll_y, expand_tools),
            (popover_index, history_index, recent_index),
        ): StartPageKeys<'_>,
    ) -> Self {
        if key.modifiers.ctrl && matches!(key.code, TuiKeyCode::Char('c' | 'C')) {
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
            let pos = next.floor_char_boundary(caret().min(next.len()));
            next.insert(pos, '\n');
            caret.set(pos + 1);
            draft.set(next);
            return;
        }
        if matches!(key.code, TuiKeyCode::BackTab) {
            if !state.modes.is_empty() {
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
        if bool::from(StartPopoverKeys(
            state,
            key,
            slash_matches,
            draft,
            caret,
            popover_index,
        )) {
            return;
        }
        () = <()>::from(StartNavigationKeys(
            state,
            key,
            draft,
            caret,
            history_index,
            recent_index,
        ));
    }
}

struct StartPopoverKeys<'a>(
    &'a StartTuiUiState,
    TuiKeyEvent,
    &'a [(String, String)],
    &'a mut Signal<String>,
    &'a mut Signal<usize>,
    &'a mut Signal<usize>,
);

impl From<StartPopoverKeys<'_>> for bool {
    fn from(
        StartPopoverKeys(state, key, slash_matches, draft, caret, popover_index): StartPopoverKeys<
            '_,
        >,
    ) -> Self {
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
        if <(usize, String)>::try_from(StartDraft(&draft(), caret())).is_ok()
            && !state.file_suggestions.is_empty()
        {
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
                    if let Ok((start, _)) =
                        <(usize, String)>::try_from(StartDraft(&draft(), caret()))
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
}

struct StartNavigationKeys<'a>(
    &'a StartTuiUiState,
    TuiKeyEvent,
    &'a mut Signal<String>,
    &'a mut Signal<usize>,
    &'a mut Signal<Option<usize>>,
    &'a mut Signal<usize>,
);

impl From<StartNavigationKeys<'_>> for () {
    fn from(
        StartNavigationKeys(state, key, draft, caret, history_index, recent_index): StartNavigationKeys<'_>,
    ) -> Self {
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
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
struct StartDraft<'a>(&'a str, usize);

impl From<StartDraft<'_>> for Vec<(String, String)> {
    fn from(draft: StartDraft<'_>) -> Self {
        let trimmed = draft.0.trim_start();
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
}

impl TryFrom<StartDraft<'_>> for (usize, String) {
    type Error = ();

    fn try_from(StartDraft(draft, caret): StartDraft<'_>) -> Result<Self, Self::Error> {
        let prefix = draft.get(..caret.min(draft.len())).ok_or(())?;
        let (before, query) = prefix.rsplit_once('@').ok_or(())?;
        let at_index = before.len();
        if !before.is_empty() && !before.chars().next_back().ok_or(())?.is_whitespace() {
            return Err(());
        }
        if query.chars().any(char::is_whitespace) {
            return Err(());
        }
        Ok((at_index, query.to_string()))
    }
}

struct SlashCommand<'a>(
    &'a str,
    &'a mut Signal<Option<PickerKind>>,
    &'a mut Signal<usize>,
);

impl From<SlashCommand<'_>> for bool {
    fn from(SlashCommand(input, picker, picker_index): SlashCommand<'_>) -> Self {
        let mut parts = input.trim().splitn(2, char::is_whitespace);
        let command = parts.next().unwrap_or_default().to_ascii_lowercase();
        let argument = parts
            .next()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        match (command.as_str(), argument) {
            ("/agent", Some(id)) => {
                let _ = send(&StartSelectAgentRequest {
                    agent_id: id.to_string(),
                });
            }
            ("/model", Some(v)) => {
                let _ = send(&StartSelectModelRequest {
                    value: v.to_string(),
                });
            }
            ("/mode", Some(v)) => {
                let _ = send(&StartSelectModeRequest {
                    value: v.to_string(),
                });
            }
            ("/resume", Some(id)) => {
                let _ = send(&StartResumeSessionRequest {
                    acp_session_id: id.to_string(),
                });
            }
            ("/agent" | "/model" | "/mode" | "/resume", None) | ("/help", _) => {
                let kind = match command.as_str() {
                    "/agent" => PickerKind::Agent,
                    "/model" => PickerKind::Model,
                    "/mode" => PickerKind::Mode,
                    "/resume" => PickerKind::Resume,
                    _ => PickerKind::Help,
                };
                picker_index.set(0);
                picker.set(Some(kind));
            }
            ("/new", _) => {
                let _ = send(&StartNewSessionRequest);
            }
            ("/clear", _) => {
                let _ = send(&StartClearTranscriptRequest);
            }
            ("/exit" | "/quit", _) => {
                let _ = send(&StartExitRequest);
            }
            _ => return false,
        }
        true
    }
}
