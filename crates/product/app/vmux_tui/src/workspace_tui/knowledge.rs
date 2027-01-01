#![allow(non_snake_case)]

use std::path::PathBuf;

use bevy_app::prelude::{App, AppExit, Plugin, Update};
use bevy_ecs::prelude::{Commands, Component, Entity, MessageWriter, On, Query};
use dioxus::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::tui::prelude::*;

use super::ListWorkspaceFiles;

use super::contract::{
    EncodedKey, KNOWLEDGE_PAGE_URL, KnowledgeTuiInitRequest, KnowledgeTuiKeyRequest,
    KnowledgeTuiUiState,
};

const BG_SURFACE: Color = Color::Rgb(24, 24, 37);
const BG_PANEL: Color = Color::Rgb(30, 30, 46);
const BG_ACTIVE: Color = Color::Rgb(49, 50, 68);
const FG_PRIMARY: Color = Color::Rgb(205, 214, 244);
const FG_MUTED: Color = Color::Rgb(147, 153, 178);
const FG_ACCENT: Color = Color::Rgb(137, 180, 250);
const FG_YELLOW: Color = Color::Rgb(249, 226, 175);

type KnowledgeRequests = (KnowledgeTuiInitRequest, KnowledgeTuiKeyRequest);

pub struct KnowledgeTuiPlugin;

impl Plugin for KnowledgeTuiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<KnowledgeTuiUiState, KnowledgeRequests>::default())
            .add_observer(on_init)
            .add_observer(on_key)
            .add_systems(Update, project_state);
        app.world_mut().spawn((
            TuiPageRegistration {
                url: KNOWLEDGE_PAGE_URL,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(Page as fn() -> _),
        ));
    }
}

#[derive(Component, Clone, Default)]
struct KnowledgePageState {
    data: KnowledgeTuiUiState,
    dirty_ui: bool,
}

fn on_init(
    trigger: On<UiEvent<KnowledgeTuiInitRequest>>,
    mut pages: Query<&mut KnowledgePageState>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let root = trigger
        .event()
        .payload
        .root
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or_else(|| vmux_profile::Paths::from(()).config.join("knowledge"));
    let mut data = KnowledgeTuiUiState {
        root: root.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let _ = KnowledgeReload::from(&mut data);
    let next = KnowledgePageState {
        data,
        dirty_ui: true,
    };
    if let Ok(mut existing) = pages.get_mut(page) {
        *existing = next;
    } else {
        commands.entity(page).insert(next);
    }
}

fn on_key(
    trigger: On<UiEvent<KnowledgeTuiKeyRequest>>,
    mut pages: Query<&mut KnowledgePageState>,
    mut exit: MessageWriter<AppExit>,
) {
    let Ok(mut state) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let req = &trigger.event().payload;
    if req.ctrl {
        if req.key == "c" {
            exit.write(AppExit::Success);
        }
        return;
    }
    if !state.data.filtering && req.key == "q" {
        exit.write(AppExit::Success);
        return;
    }
    if state.data.filtering {
        match req.key.as_str() {
            "Escape" | "Enter" => state.data.filtering = false,
            "Backspace" => {
                state.data.filter.pop();
                state.data.selected = 0;
                let _ = KnowledgeSelectionRead::from(&mut state.data);
            }
            other if other.chars().count() == 1 => {
                state.data.filter.push_str(other);
                state.data.selected = 0;
                let _ = KnowledgeSelectionRead::from(&mut state.data);
            }
            _ => {}
        }
    } else {
        let needle = state.data.filter.trim().to_ascii_lowercase();
        let filtered_len = state
            .data
            .notes
            .iter()
            .filter(|note| needle.is_empty() || note.to_ascii_lowercase().contains(&needle))
            .count();
        match req.key.as_str() {
            "j" | "Down" if state.data.selected + 1 < filtered_len => {
                state.data.selected += 1;
                let _ = KnowledgeSelectionRead::from(&mut state.data);
            }
            "k" | "Up" => {
                state.data.selected = state.data.selected.saturating_sub(1);
                let _ = KnowledgeSelectionRead::from(&mut state.data);
            }
            "/" => {
                state.data.filtering = true;
                state.data.filter.clear();
                state.data.selected = 0;
                let _ = KnowledgeSelectionRead::from(&mut state.data);
            }
            "r" => {
                let _ = KnowledgeReload::from(&mut state.data);
            }
            _ => {}
        }
    }
    state.dirty_ui = true;
}

fn project_state(
    mut pages: Query<(Entity, &mut KnowledgePageState)>,
    mut writer: UiStateWriter<KnowledgeTuiUiState>,
) {
    for (entity, mut state) in &mut pages {
        if !state.dirty_ui {
            continue;
        }
        state.dirty_ui = false;
        writer.push(entity, state.data.clone());
    }
}

struct KnowledgeReload;

impl From<&mut KnowledgeTuiUiState> for KnowledgeReload {
    fn from(state: &mut KnowledgeTuiUiState) -> Self {
        let root = PathBuf::from(&state.root);
        state.notes = Vec::from(ListWorkspaceFiles {
            root,
            ext_filter: Some("md"),
        });
        let needle = state.filter.trim().to_ascii_lowercase();
        let filtered_len = state
            .notes
            .iter()
            .filter(|note| needle.is_empty() || note.to_ascii_lowercase().contains(&needle))
            .count();
        state.selected = state.selected.min(filtered_len.saturating_sub(1));
        let _ = KnowledgeSelectionRead::from(state);
        Self
    }
}

struct KnowledgeSelectionRead;

impl From<&mut KnowledgeTuiUiState> for KnowledgeSelectionRead {
    fn from(state: &mut KnowledgeTuiUiState) -> Self {
        let needle = state.filter.trim().to_ascii_lowercase();
        let Some(rel) = state
            .notes
            .iter()
            .filter(|note| needle.is_empty() || note.to_ascii_lowercase().contains(&needle))
            .nth(state.selected)
            .cloned()
        else {
            state.content = "No notes found.".to_string();
            return Self;
        };
        let path = PathBuf::from(&state.root).join(&rel);
        match String::try_from(vmux_path::BoundedRegular(path.as_ref(), 2 * 1024 * 1024)) {
            Ok(body) => {
                state.content = body;
                state.scroll_top = 0;
                state.status_message = rel;
            }
            Err(error) => {
                state.content = error.to_string();
            }
        }
        Self
    }
}

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<KnowledgeTuiUiState>().state.read().clone();
    let needle = state.filter.trim().to_ascii_lowercase();
    let filtered_notes: Vec<(usize, String)> = state
        .notes
        .iter()
        .filter(|note| needle.is_empty() || note.to_ascii_lowercase().contains(&needle))
        .enumerate()
        .map(|(idx, note)| (idx, note.clone()))
        .collect();
    let filtered_count = filtered_notes.len();
    let note_start = state.selected.saturating_sub(27);
    let visible_notes: Vec<(usize, String)> = filtered_notes
        .into_iter()
        .skip(note_start)
        .take(28)
        .collect();
    let content_lines: Vec<(usize, String)> = state
        .content
        .lines()
        .enumerate()
        .skip(state.scroll_top)
        .take(28)
        .map(|(i, line)| (i, line.to_string()))
        .collect();

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: BG_PANEL,
            fg: FG_PRIMARY,
            on_key: move |key: TuiKeyEvent| {
                if let Ok((encoded, ctrl)) = <(String, bool)>::try_from(EncodedKey(key)) {
                    let _ = send(&KnowledgeTuiKeyRequest { key: encoded, ctrl });
                }
            },
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: BG_SURFACE,
                Badge { label: "vmux knowledge".to_string(), fg: Color::Rgb(17, 17, 27), bg: FG_ACCENT, bold: true }
                Text { text: state.status_message.clone(), fg: FG_PRIMARY, flex_grow: 1.0 }
                Text { text: format!("{filtered_count} notes"), fg: FG_MUTED }
            }
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                View {
                    direction: Direction::Column,
                    width: Val::Px(28.0),
                    height: Val::Percent(100.0),
                    bg: BG_SURFACE,
                    padding: EdgeInsets::from(1),
                    Text { text: "NOTES".to_string(), fg: FG_ACCENT, bold: true }
                    for (idx, note) in visible_notes {
                        View {
                            key: "{idx}",
                            width: Val::Percent(100.0),
                            height: Val::Px(1.0),
                            bg: if idx == state.selected { BG_ACTIVE } else { BG_SURFACE },
                            Text {
                                text: note,
                                fg: if idx == state.selected { FG_PRIMARY } else { FG_MUTED },
                            }
                        }
                    }
                }
                View {
                    direction: Direction::Column,
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    bg: BG_PANEL,
                    padding: EdgeInsets::from(1),
                    for (idx, line) in content_lines {
                        Text { key: "{idx}", text: line, fg: FG_PRIMARY }
                    }
                }
            }
            View {
                direction: Direction::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 2,
                bg: BG_SURFACE,
                if state.filtering {
                    Text { text: format!("/{}", state.filter), fg: FG_YELLOW, flex_grow: 1.0 }
                } else {
                    Text { text: state.root.clone(), fg: FG_MUTED, flex_grow: 1.0 }
                }
                KeyHint { shortcut: "j/k".to_string(), label: "select".to_string(), key_fg: FG_ACCENT, label_fg: FG_MUTED }
                KeyHint { shortcut: "/".to_string(), label: "filter".to_string(), key_fg: FG_YELLOW, label_fg: FG_MUTED }
                KeyHint { shortcut: "r".to_string(), label: "refresh".to_string(), key_fg: FG_MUTED, label_fg: FG_MUTED }
                KeyHint { shortcut: "q".to_string(), label: "quit".to_string(), key_fg: FG_MUTED, label_fg: FG_MUTED }
            }
        }
    }
}
