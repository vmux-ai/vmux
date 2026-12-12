#![allow(non_snake_case)]

use std::path::PathBuf;

use bevy::prelude::{
    App, AppExit, Commands, Component, Entity, MessageWriter, On, Plugin, Query, Update,
};
use dioxus::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter};
use vmux_tui_dom::prelude::*;
use vmux_ui::hooks::{send, use_theme, use_ui_state};

use crate::driver::io::TuiFs;

use super::contract::{
    EDITOR_PAGE_URL, EditorMode, EditorTuiInitRequest, EditorTuiKeyRequest,
    EditorTuiOpenFileRequest, EditorTuiUiState, EncodedKey, FILE_PAGE_PREFIX,
};

const BG_SURFACE: Color = Color::Rgb(24, 24, 37);
const BG_PANEL: Color = Color::Rgb(30, 30, 46);
const BG_ACTIVE: Color = Color::Rgb(49, 50, 68);
const FG_PRIMARY: Color = Color::Rgb(205, 214, 244);
const FG_MUTED: Color = Color::Rgb(147, 153, 178);
const FG_ACCENT: Color = Color::Rgb(137, 180, 250);
const FG_GREEN: Color = Color::Rgb(166, 227, 161);
const FG_YELLOW: Color = Color::Rgb(249, 226, 175);

type EditorRequests = (
    EditorTuiInitRequest,
    EditorTuiOpenFileRequest,
    EditorTuiKeyRequest,
);

pub struct EditorTuiPlugin;

impl Plugin for EditorTuiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<EditorTuiUiState, EditorRequests>::default())
            .add_observer(on_init)
            .add_observer(on_open_file)
            .add_observer(on_key)
            .add_systems(Update, project_state);
        app.world_mut()
            .spawn((TuiPageRegistration::subtree(EDITOR_PAGE_URL, Page),));
        app.world_mut()
            .spawn((TuiPageRegistration::subtree(FILE_PAGE_PREFIX, Page),));
    }
}

#[derive(Component, Clone, Default)]
struct EditorPageState {
    data: EditorTuiUiState,
    dirty_ui: bool,
}

fn on_init(
    trigger: On<UiEvent<EditorTuiInitRequest>>,
    mut pages: Query<&mut EditorPageState>,
    mut commands: Commands,
) {
    let page = trigger.event().page;
    let req = &trigger.event().payload;
    let root = PathBuf::from(&req.workspace);
    let files = TuiFs::list_workspace_files(&root, None);
    let active_file = req
        .file
        .clone()
        .or_else(|| files.first().cloned())
        .unwrap_or_default();
    let selected_file = files
        .iter()
        .position(|item| item == &active_file)
        .unwrap_or(0);
    let mut data = EditorTuiUiState {
        workspace: req.workspace.clone(),
        active_file: active_file.clone(),
        files,
        selected_file,
        sidebar_open: true,
        focus_sidebar: false,
        mode: EditorMode::Normal,
        lines: vec![String::new()],
        cursor_line: 0,
        cursor_col: 0,
        scroll_top: 0,
        dirty: false,
        search_query: String::new(),
        status_message: String::new(),
    };
    EditorFileLoader(&mut data).load(&active_file);
    let next = EditorPageState {
        data,
        dirty_ui: true,
    };
    if let Ok(mut existing) = pages.get_mut(page) {
        *existing = next;
    } else {
        commands.entity(page).insert(next);
    }
}

fn on_open_file(
    trigger: On<UiEvent<EditorTuiOpenFileRequest>>,
    mut pages: Query<&mut EditorPageState>,
) {
    let Ok(mut state) = pages.get_mut(trigger.event().page) else {
        return;
    };
    EditorFileLoader(&mut state.data).load(&trigger.event().payload.path);
    state.dirty_ui = true;
}

fn on_key(
    trigger: On<UiEvent<EditorTuiKeyRequest>>,
    mut pages: Query<&mut EditorPageState>,
    mut exit: MessageWriter<AppExit>,
) {
    let Ok(mut state) = pages.get_mut(trigger.event().page) else {
        return;
    };
    let req = &trigger.event().payload;
    if EditorKeyHandler(&mut state.data).apply(&req.key, req.ctrl) {
        exit.write(AppExit::Success);
    }
    state.dirty_ui = true;
}

fn project_state(
    mut pages: Query<(Entity, &mut EditorPageState)>,
    mut writer: UiStateWriter<EditorTuiUiState>,
) {
    for (entity, mut state) in &mut pages {
        if !state.dirty_ui {
            continue;
        }
        state.dirty_ui = false;
        writer.push(entity, state.data.clone());
    }
}

struct EditorFileLoader<'a>(&'a mut EditorTuiUiState);

impl EditorFileLoader<'_> {
    fn load(self, rel_or_abs: &str) {
        if rel_or_abs.is_empty() {
            return;
        }
        let path = Self::resolve_path(&self.0.workspace, rel_or_abs);
        match TuiFs::read_text_file(&path) {
            Ok(text) => {
                let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
                if lines.is_empty() {
                    lines.push(String::new());
                }
                self.0.active_file = rel_or_abs.to_string();
                self.0.lines = lines;
                self.0.cursor_line = 0;
                self.0.cursor_col = 0;
                self.0.scroll_top = 0;
                self.0.dirty = false;
                self.0.status_message = format!("opened {rel_or_abs}");
            }
            Err(error) => {
                self.0.status_message = error;
            }
        }
    }

    fn save(self) {
        if self.0.active_file.is_empty() {
            return;
        }
        let path = Self::resolve_path(&self.0.workspace, &self.0.active_file);
        let mut content = self.0.lines.join("\n");
        content.push('\n');
        match TuiFs::write_text_file(&path, &content) {
            Ok(()) => {
                self.0.dirty = false;
                self.0.status_message = format!("saved {}", self.0.active_file);
            }
            Err(error) => {
                self.0.status_message = error;
            }
        }
    }

    fn resolve_path(workspace: &str, file: &str) -> PathBuf {
        let candidate = PathBuf::from(file);
        if candidate.is_absolute() {
            candidate
        } else {
            PathBuf::from(workspace).join(candidate)
        }
    }
}

struct EditorKeyHandler<'a>(&'a mut EditorTuiUiState);

impl EditorKeyHandler<'_> {
    fn apply(mut self, key: &str, ctrl: bool) -> bool {
        if ctrl {
            match key {
                "c" => return true,
                "s" => EditorFileLoader(self.0).save(),
                "b" => {
                    self.0.sidebar_open = !self.0.sidebar_open;
                    self.0.focus_sidebar &= self.0.sidebar_open;
                }
                _ => {}
            }
            return false;
        }
        match self.0.mode {
            EditorMode::Normal => self.handle_normal(key),
            EditorMode::Insert => {
                EditorBufferEdit(self.0).handle_insert(key);
                false
            }
            EditorMode::Search => {
                EditorBufferEdit(self.0).handle_search(key);
                false
            }
        }
    }

    fn handle_normal(&mut self, key: &str) -> bool {
        if key == "q" {
            return true;
        }
        if key == "Tab" && self.0.sidebar_open {
            self.0.focus_sidebar = !self.0.focus_sidebar;
            return false;
        }
        if self.0.focus_sidebar {
            match key {
                "j" | "Down" if self.0.selected_file + 1 < self.0.files.len() => {
                    self.0.selected_file += 1;
                }
                "k" | "Up" => {
                    self.0.selected_file = self.0.selected_file.saturating_sub(1);
                }
                "Enter" => {
                    if let Some(file) = self.0.files.get(self.0.selected_file).cloned() {
                        EditorFileLoader(self.0).load(&file);
                        self.0.focus_sidebar = false;
                    }
                }
                _ => {}
            }
            return false;
        }
        let max_line = self.0.lines.len().saturating_sub(1);
        match key {
            "j" | "Down" => {
                self.0.cursor_line = (self.0.cursor_line + 1).min(max_line);
                EditorBufferEdit(self.0).clamp_col();
            }
            "k" | "Up" => {
                self.0.cursor_line = self.0.cursor_line.saturating_sub(1);
                EditorBufferEdit(self.0).clamp_col();
            }
            "h" | "Left" => self.0.cursor_col = self.0.cursor_col.saturating_sub(1),
            "l" | "Right" => {
                let len = EditorBufferEdit(self.0).line_chars();
                self.0.cursor_col = (self.0.cursor_col + 1).min(len);
            }
            "i" => self.0.mode = EditorMode::Insert,
            "a" => {
                let len = EditorBufferEdit(self.0).line_chars();
                self.0.cursor_col = (self.0.cursor_col + 1).min(len);
                self.0.mode = EditorMode::Insert;
            }
            "o" => {
                let insert_at = (self.0.cursor_line + 1).min(self.0.lines.len());
                self.0.lines.insert(insert_at, String::new());
                self.0.cursor_line = insert_at;
                self.0.cursor_col = 0;
                self.0.dirty = true;
                self.0.mode = EditorMode::Insert;
            }
            "d" if self.0.lines.len() > 1 => {
                self.0.lines.remove(self.0.cursor_line);
                self.0.cursor_line = self.0.cursor_line.min(self.0.lines.len() - 1);
                EditorBufferEdit(self.0).clamp_col();
                self.0.dirty = true;
            }
            "/" => {
                self.0.search_query.clear();
                self.0.mode = EditorMode::Search;
            }
            _ => {}
        }
        EditorBufferEdit(self.0).sync_scroll();
        false
    }
}

struct EditorBufferEdit<'a>(&'a mut EditorTuiUiState);

impl EditorBufferEdit<'_> {
    fn handle_insert(&mut self, key: &str) {
        match key {
            "Escape" => self.0.mode = EditorMode::Normal,
            "Enter" => {
                let line = self.0.lines[self.0.cursor_line].clone();
                let split_byte = Self::byte_index(&line, self.0.cursor_col);
                let (left, right) = line.split_at(split_byte);
                self.0.lines[self.0.cursor_line] = left.to_string();
                self.0
                    .lines
                    .insert(self.0.cursor_line + 1, right.to_string());
                self.0.cursor_line += 1;
                self.0.cursor_col = 0;
                self.0.dirty = true;
            }
            "Backspace" => {
                if self.0.cursor_col > 0 {
                    let line = &mut self.0.lines[self.0.cursor_line];
                    let end = Self::byte_index(line, self.0.cursor_col);
                    let start = Self::byte_index(line, self.0.cursor_col - 1);
                    line.replace_range(start..end, "");
                    self.0.cursor_col -= 1;
                    self.0.dirty = true;
                } else if self.0.cursor_line > 0 {
                    let tail = self.0.lines.remove(self.0.cursor_line);
                    self.0.cursor_line -= 1;
                    self.0.cursor_col = self.line_chars();
                    self.0.lines[self.0.cursor_line].push_str(&tail);
                    self.0.dirty = true;
                }
            }
            other if other.chars().count() == 1 => {
                let line = &mut self.0.lines[self.0.cursor_line];
                let idx = Self::byte_index(line, self.0.cursor_col);
                line.insert_str(idx, other);
                self.0.cursor_col += 1;
                self.0.dirty = true;
            }
            _ => {}
        }
        self.sync_scroll();
    }

    fn handle_search(&mut self, key: &str) {
        match key {
            "Escape" => self.0.mode = EditorMode::Normal,
            "Enter" => {
                let needle = self.0.search_query.to_ascii_lowercase();
                if !needle.is_empty()
                    && let Some(found) = self
                        .0
                        .lines
                        .iter()
                        .enumerate()
                        .skip(self.0.cursor_line + 1)
                        .chain(self.0.lines.iter().enumerate().take(self.0.cursor_line + 1))
                        .find(|(_, line)| line.to_ascii_lowercase().contains(&needle))
                        .map(|(idx, _)| idx)
                {
                    self.0.cursor_line = found;
                    self.0.cursor_col = 0;
                    self.sync_scroll();
                }
                self.0.mode = EditorMode::Normal;
            }
            "Backspace" => {
                self.0.search_query.pop();
            }
            other if other.chars().count() == 1 => {
                self.0.search_query.push_str(other);
            }
            _ => {}
        }
    }

    fn line_chars(&self) -> usize {
        self.0
            .lines
            .get(self.0.cursor_line)
            .map_or(0, |line| line.chars().count())
    }

    fn clamp_col(&mut self) {
        self.0.cursor_col = self.0.cursor_col.min(self.line_chars());
    }

    fn sync_scroll(&mut self) {
        if self.0.cursor_line < self.0.scroll_top {
            self.0.scroll_top = self.0.cursor_line;
        } else if self.0.cursor_line >= self.0.scroll_top + 22 {
            self.0.scroll_top = self.0.cursor_line.saturating_sub(21);
        }
    }

    fn byte_index(text: &str, char_pos: usize) -> usize {
        text.char_indices()
            .nth(char_pos)
            .map_or(text.len(), |(byte_idx, _)| byte_idx)
    }
}

#[component]
pub fn Page() -> Element {
    use_theme();
    let state = use_ui_state::<EditorTuiUiState>().state.read().clone();
    let (mode_label, mode_bg) = match state.mode {
        EditorMode::Normal => ("NORMAL", FG_ACCENT),
        EditorMode::Insert => ("INSERT", FG_GREEN),
        EditorMode::Search => ("SEARCH", FG_YELLOW),
    };
    let dirty_mark = if state.dirty { " *" } else { "" };
    let header_file = if state.active_file.is_empty() {
        "untitled".to_string()
    } else {
        format!("{}{dirty_mark}", state.active_file)
    };
    let visible_lines: Vec<(usize, String)> = state
        .lines
        .iter()
        .enumerate()
        .skip(state.scroll_top)
        .take(28)
        .map(|(i, line)| (i, line.clone()))
        .collect();
    let file_start = state.selected_file.saturating_sub(27);
    let visible_files: Vec<(usize, String)> = state
        .files
        .iter()
        .enumerate()
        .skip(file_start)
        .take(28)
        .map(|(i, f)| (i, f.clone()))
        .collect();

    rsx! {
        View {
            direction: FlexDirection::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: BG_PANEL,
            fg: FG_PRIMARY,
            on_key: move |key: TuiKeyEvent| {
                if let Some((encoded, ctrl)) = EncodedKey(key).encode() {
                    let _ = send(&EditorTuiKeyRequest { key: encoded, ctrl });
                }
            },
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: BG_SURFACE,
                Badge { label: "vmux edit".to_string(), fg: Color::Rgb(17, 17, 27), bg: mode_bg, bold: true }
                Badge { label: mode_label.to_string(), fg: Color::Rgb(17, 17, 27), bg: mode_bg, bold: true }
                Text { text: header_file, fg: FG_PRIMARY, bold: true, flex_grow: 1.0 }
                Text {
                    text: format!("Ln {}, Col {}", state.cursor_line + 1, state.cursor_col + 1),
                    fg: FG_MUTED,
                }
            }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                if state.sidebar_open {
                    View {
                        direction: FlexDirection::Column,
                        width: Val::Px(26.0),
                        height: Val::Percent(100.0),
                        bg: BG_SURFACE,
                        padding: EdgeInsets::all(1),
                        Text { text: "FILES".to_string(), fg: FG_ACCENT, bold: true }
                        for (idx, file) in visible_files {
                            View {
                                key: "{idx}",
                                width: Val::Percent(100.0),
                                height: Val::Px(1.0),
                                bg: if idx == state.selected_file { BG_ACTIVE } else { BG_SURFACE },
                                Text {
                                    text: file,
                                    fg: if idx == state.selected_file { FG_PRIMARY } else { FG_MUTED },
                                }
                            }
                        }
                    }
                }
                View {
                    direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    bg: BG_PANEL,
                    padding: EdgeInsets::all(1),
                    for (idx, line) in visible_lines {
                        View {
                            key: "{idx}",
                            direction: FlexDirection::Row,
                            width: Val::Percent(100.0),
                            height: Val::Px(1.0),
                            column_gap: 1,
                            bg: if idx == state.cursor_line { BG_ACTIVE } else { BG_PANEL },
                            Text {
                                text: format!("{:>4}", idx + 1),
                                fg: if idx == state.cursor_line { FG_ACCENT } else { FG_MUTED },
                            }
                            Text { text: line, fg: FG_PRIMARY, flex_grow: 1.0 }
                        }
                    }
                }
            }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 2,
                bg: BG_SURFACE,
                if state.mode == EditorMode::Search {
                    Text { text: format!("/{}", state.search_query), fg: FG_YELLOW, flex_grow: 1.0 }
                } else {
                    Text { text: state.status_message.clone(), fg: FG_MUTED, flex_grow: 1.0 }
                }
                KeyHint { shortcut: "i".to_string(), label: "insert".to_string(), key_fg: FG_ACCENT, label_fg: FG_MUTED }
                KeyHint { shortcut: "Ctrl+S".to_string(), label: "save".to_string(), key_fg: FG_GREEN, label_fg: FG_MUTED }
                KeyHint { shortcut: "Ctrl+B".to_string(), label: "files".to_string(), key_fg: FG_MUTED, label_fg: FG_MUTED }
                KeyHint { shortcut: "q".to_string(), label: "quit".to_string(), key_fg: FG_MUTED, label_fg: FG_MUTED }
            }
        }
    }
}
