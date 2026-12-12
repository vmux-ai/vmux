#![allow(non_snake_case)]

use std::path::PathBuf;

use bevy::prelude::{
    App, AppExit, Commands, Component, Entity, MessageWriter, On, Plugin, Query, Update,
};
use dioxus::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter};
use vmux_tui_dom::prelude::*;
use vmux_tui_dom::theme::ThemeStore;
use vmux_ui::hooks::{send, use_theme, use_ui_state};

use crate::driver::io::TuiFs;

use super::contract::{
    EDITOR_PAGE_URL, EditorMode, EditorTuiInitRequest, EditorTuiKeyRequest,
    EditorTuiOpenFileRequest, EditorTuiUiState, EncodedKey, FILE_PAGE_PREFIX,
};
use super::editor_input::EditorKeyHandler;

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
        .as_deref()
        .map(|raw| EditorFileLoader::display_path(&req.workspace, raw))
        .or_else(|| files.first().cloned())
        .unwrap_or_default();
    let selected_file = EditorFileLoader::find_file_index(&files, &active_file).unwrap_or(0);
    let mut data = EditorTuiUiState {
        workspace: req.workspace.clone(),
        active_file: active_file.clone(),
        files,
        selected_file,
        sidebar_open: req.file.is_none(),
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

pub(super) struct EditorFileLoader<'a>(pub(super) &'a mut EditorTuiUiState);

impl EditorFileLoader<'_> {
    pub(super) fn load(self, rel_or_abs: &str) {
        if rel_or_abs.is_empty() {
            return;
        }
        let path = Self::resolve_path(&self.0.workspace, rel_or_abs);
        let display = Self::display_path(&self.0.workspace, rel_or_abs);
        match TuiFs::read_text_file(&path) {
            Ok(text) => {
                let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
                if lines.is_empty() {
                    lines.push(String::new());
                }
                if let Some(index) = Self::find_file_index(&self.0.files, &display) {
                    self.0.selected_file = index;
                }
                self.0.active_file = display.clone();
                self.0.lines = lines;
                self.0.cursor_line = 0;
                self.0.cursor_col = 0;
                self.0.scroll_top = 0;
                self.0.dirty = false;
                self.0.status_message = format!("opened {display}");
            }
            Err(error) => {
                self.0.status_message = error;
            }
        }
    }

    pub(super) fn save(self) {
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

    fn display_path(workspace: &str, file: &str) -> String {
        let candidate = PathBuf::from(file);
        let root = PathBuf::from(workspace);
        if let Ok(rel) = candidate.strip_prefix(&root) {
            return rel.to_string_lossy().into_owned();
        }
        if let (Ok(canon_file), Ok(canon_root)) = (candidate.canonicalize(), root.canonicalize())
            && let Ok(rel) = canon_file.strip_prefix(&canon_root)
        {
            return rel.to_string_lossy().into_owned();
        }
        if candidate.is_absolute()
            && let Some(name) = candidate.file_name().and_then(|n| n.to_str())
        {
            return name.to_string();
        }
        file.trim_start_matches("./").to_string()
    }

    fn find_file_index(files: &[String], target: &str) -> Option<usize> {
        let clean = target.trim_start_matches("./");
        files.iter().position(|item| item == clean).or_else(|| {
            files
                .iter()
                .position(|item| item.ends_with(&format!("/{clean}")))
        })
    }
}

struct EditorSyntaxLine<'a>(&'a str);

impl EditorSyntaxLine<'_> {
    fn tokens(self, palette: vmux_tui_dom::theme::Palette) -> Vec<(String, Color, bool)> {
        let trimmed = self.0.trim_start();
        if trimmed.starts_with("#[") {
            return vec![(self.0.to_string(), Color::from(palette.gold), false)];
        }
        let mut spans = Vec::new();
        let mut chars = self.0.char_indices().peekable();
        while let Some(&(start, ch)) = chars.peek() {
            if ch == '"' {
                chars.next();
                let mut end = self.0.len();
                while let Some((idx, c)) = chars.next() {
                    if c == '\\' {
                        chars.next();
                    } else if c == '"' {
                        end = idx + 1;
                        break;
                    }
                }
                if let Some(slice) = self.0.get(start..end) {
                    spans.push((slice.to_string(), Color::from(palette.green), false));
                }
            } else if ch.is_ascii_alphabetic() || ch == '_' {
                let mut end = start;
                while let Some(&(idx, c)) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        end = idx + c.len_utf8();
                        chars.next();
                    } else {
                        break;
                    }
                }
                let word = self.0.get(start..end).unwrap_or_default();
                let (fg, bold) = match word {
                    "pub" | "fn" | "struct" | "enum" | "impl" | "for" | "let" | "mut" | "use"
                    | "mod" | "if" | "else" | "match" | "return" | "const" | "trait" | "where" => {
                        (Color::from(palette.accent), true)
                    }
                    "Self" | "u8" | "u16" | "u32" | "u64" | "usize" | "i32" | "i64" | "bool"
                    | "String" | "Option" | "Result" | "Vec" | "HashMap" => {
                        (Color::from(palette.primary), false)
                    }
                    _ if word.starts_with(|c: char| c.is_ascii_uppercase()) => {
                        (Color::from(palette.primary), false)
                    }
                    _ => (Color::from(palette.fg), false),
                };
                spans.push((word.to_string(), fg, bold));
            } else if ch.is_ascii_digit() {
                let mut end = start;
                while let Some(&(idx, c)) = chars.peek() {
                    if c.is_ascii_alphanumeric() || c == '_' {
                        end = idx + c.len_utf8();
                        chars.next();
                    } else {
                        break;
                    }
                }
                if let Some(slice) = self.0.get(start..end) {
                    spans.push((slice.to_string(), Color::from(palette.gold), false));
                }
            } else {
                let mut end = start + ch.len_utf8();
                chars.next();
                while let Some(&(idx, c)) = chars.peek() {
                    if c == '"' || c.is_ascii_alphanumeric() || c == '_' {
                        break;
                    }
                    end = idx + c.len_utf8();
                    chars.next();
                }
                if let Some(slice) = self.0.get(start..end) {
                    spans.push((slice.to_string(), Color::from(palette.fg), false));
                }
            }
        }
        spans
    }
}

#[component]
pub fn Page() -> Element {
    use_theme();
    let preset = ThemeStore::load();
    let palette = preset.palette();
    let bg_surface = Color::from(palette.header);
    let bg_panel = Color::from(palette.bg);
    let bg_active = Color::from(palette.surface);
    let fg_primary = Color::from(palette.fg);
    let fg_muted = Color::from(palette.muted);
    let fg_accent = Color::from(palette.primary);
    let fg_green = Color::from(palette.green);
    let fg_yellow = Color::from(palette.gold);
    let badge_fg = if preset.is_light() {
        Color::Rgb(255, 255, 255)
    } else {
        Color::from(palette.bg)
    };
    let state = use_ui_state::<EditorTuiUiState>().state.read().clone();
    let (mode_label, mode_bg) = match state.mode {
        EditorMode::Normal => ("NORMAL", fg_accent),
        EditorMode::Insert => ("INSERT", fg_green),
        EditorMode::Search => ("SEARCH", fg_yellow),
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
            bg: bg_panel,
            fg: fg_primary,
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
                bg: bg_surface,
                Badge { label: "vmux edit".to_string(), fg: badge_fg, bg: mode_bg, bold: true }
                Badge { label: mode_label.to_string(), fg: badge_fg, bg: mode_bg, bold: true }
                Text { text: header_file, fg: fg_primary, bold: true, flex_grow: 1.0 }
                Text {
                    text: format!("Ln {}, Col {}", state.cursor_line + 1, state.cursor_col + 1),
                    fg: fg_muted,
                }
            }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                if state.sidebar_open {
                    View {
                        direction: FlexDirection::Column,
                        width: Val::Px(22.0),
                        height: Val::Percent(100.0),
                        bg: bg_surface,
                        padding: EdgeInsets::all(1),
                        Text { text: "FILES".to_string(), fg: fg_accent, bold: true }
                        for (idx, file) in visible_files {
                            View {
                                key: "{idx}",
                                width: Val::Percent(100.0),
                                height: Val::Px(1.0),
                                bg: if idx == state.selected_file { bg_active } else { bg_surface },
                                Text {
                                    text: file,
                                    fg: if idx == state.selected_file { fg_primary } else { fg_muted },
                                }
                            }
                        }
                    }
                }
                View {
                    direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    bg: bg_panel,
                    padding: EdgeInsets::all(1),
                    for (idx, line) in visible_lines {
                        {
                            let row_bg = if idx == state.cursor_line { bg_active } else { bg_panel };
                            let spans = if state.active_file.ends_with(".rs") {
                                EditorSyntaxLine(&line).tokens(palette)
                            } else {
                                vec![(line, fg_primary, false)]
                            };
                            rsx! {
                                View {
                                    key: "{idx}",
                                    direction: FlexDirection::Row,
                                    width: Val::Percent(100.0),
                                    height: Val::Px(1.0),
                                    bg: row_bg,
                                    Text {
                                        text: format!("{:>4} ", idx + 1),
                                        fg: if idx == state.cursor_line { fg_accent } else { fg_muted },
                                        bg: row_bg,
                                    }
                                    for (s_idx, (chunk, s_fg, s_bold)) in spans.into_iter().enumerate() {
                                        Text {
                                            key: "{idx}-{s_idx}",
                                            text: chunk,
                                            fg: s_fg,
                                            bg: row_bg,
                                            bold: s_bold,
                                            wrap: TextWrap::None,
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            View {
                direction: FlexDirection::Row,
                width: Val::Percent(100.0),
                height: Val::Px(1.0),
                column_gap: 1,
                bg: bg_surface,
                if state.mode == EditorMode::Search {
                    Text { text: format!("/{}", state.search_query), fg: fg_yellow, flex_grow: 1.0 }
                } else {
                    Text { text: state.status_message.clone(), fg: fg_muted, flex_grow: 1.0 }
                }
                KeyHint { shortcut: "i".to_string(), label: "insert".to_string(), key_fg: fg_accent, label_fg: fg_muted }
                KeyHint { shortcut: "Ctrl+S".to_string(), label: "save".to_string(), key_fg: fg_green, label_fg: fg_muted }
                KeyHint { shortcut: "Ctrl+B".to_string(), label: "files".to_string(), key_fg: fg_muted, label_fg: fg_muted }
                KeyHint { shortcut: "q".to_string(), label: "quit".to_string(), key_fg: fg_muted, label_fg: fg_muted }
            }
        }
    }
}
