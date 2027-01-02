#![allow(non_snake_case)]

use std::path::PathBuf;

use bevy_app::prelude::{App, AppExit, Plugin, Update};
use bevy_ecs::prelude::{Commands, Component, Entity, MessageWriter, On, Query};
use dioxus::prelude::*;
use vmux_ecs::{UiEvent, UiPlugin, UiStateWriter};
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::tui::Palette;
use vmux_ui::tui::prelude::*;

use super::ListWorkspaceFiles;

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
        app.world_mut().spawn((
            TuiPageRegistration {
                url: EDITOR_PAGE_URL,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(Page as fn() -> _),
        ));
        app.world_mut().spawn((
            TuiPageRegistration {
                url: FILE_PAGE_PREFIX,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(Page as fn() -> _),
        ));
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
    let files = Vec::from(ListWorkspaceFiles {
        root: root.clone(),
        ext_filter: None,
    });
    let active_file = req
        .file
        .as_deref()
        .map(|raw| {
            let candidate = PathBuf::from(raw);
            if let Ok(rel) = candidate.strip_prefix(&root) {
                rel.to_string_lossy().into_owned()
            } else if let (Ok(cf), Ok(cr)) = (candidate.canonicalize(), root.canonicalize())
                && let Ok(rel) = cf.strip_prefix(&cr)
            {
                rel.to_string_lossy().into_owned()
            } else if candidate.is_absolute() {
                candidate.to_string_lossy().into_owned()
            } else {
                raw.trim_start_matches("./").to_string()
            }
        })
        .or_else(|| files.first().cloned())
        .unwrap_or_default();
    let clean_active = active_file.trim_start_matches("./");
    let selected_file = files
        .iter()
        .position(|item| item == clean_active)
        .or_else(|| {
            files
                .iter()
                .position(|item| item.ends_with(&format!("/{clean_active}")))
        })
        .unwrap_or(0);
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
    () = <()>::from(EditorFileLoader(&mut data, Some(&active_file)));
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
    () = <()>::from(EditorFileLoader(
        &mut state.data,
        Some(trigger.event().payload.path.as_str()),
    ));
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
    if bool::from(EditorKeyHandler(&mut state.data, &req.key, req.ctrl)) {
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

pub(super) struct EditorFileLoader<'a>(
    pub(super) &'a mut EditorTuiUiState,
    pub(super) Option<&'a str>,
);

impl From<EditorFileLoader<'_>> for () {
    fn from(EditorFileLoader(state, rel_or_abs): EditorFileLoader<'_>) {
        let Some(rel_or_abs) = rel_or_abs else {
            if state.active_file.is_empty() {
                return;
            }
            let path = PathBuf::from(&state.workspace).join(&state.active_file);
            let content = format!("{}\n", state.lines.join("\n"));
            match vmux_path::AtomicPublication::from((path.as_ref(), content.as_bytes(), 0o644))
                .result
            {
                Ok(()) => {
                    state.dirty = false;
                    state.status_message = format!("saved {}", state.active_file);
                }
                Err(error) => {
                    state.status_message = error.to_string();
                }
            }
            return;
        };
        if rel_or_abs.is_empty() {
            return;
        }
        let path = PathBuf::from(&state.workspace).join(rel_or_abs);
        let candidate = PathBuf::from(rel_or_abs);
        let root = PathBuf::from(&state.workspace);
        let display = if let Ok(rel) = candidate.strip_prefix(&root) {
            rel.to_string_lossy().into_owned()
        } else if let (Ok(cf), Ok(cr)) = (candidate.canonicalize(), root.canonicalize())
            && let Ok(rel) = cf.strip_prefix(&cr)
        {
            rel.to_string_lossy().into_owned()
        } else if candidate.is_absolute() {
            candidate.to_string_lossy().into_owned()
        } else {
            rel_or_abs.trim_start_matches("./").to_string()
        };
        let text = match String::try_from(vmux_path::BoundedRegular(path.as_ref(), 2 * 1024 * 1024))
        {
            Ok(text) => text,
            Err(error) => {
                state.status_message = error.to_string();
                return;
            }
        };
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        if lines.is_empty() {
            lines.push(String::new());
        }
        let clean = display.trim_start_matches("./");
        if let Some(index) = state
            .files
            .iter()
            .position(|item| item == clean)
            .or_else(|| {
                state
                    .files
                    .iter()
                    .position(|item| item.ends_with(&format!("/{clean}")))
            })
        {
            state.selected_file = index;
        }
        state.active_file = display.clone();
        state.lines = lines;
        state.cursor_line = 0;
        state.cursor_col = 0;
        state.scroll_top = 0;
        state.dirty = false;
        state.status_message = format!("opened {display}");
    }
}

struct EditorSyntaxLine<'a> {
    line: &'a str,
    palette: Palette,
}

impl From<EditorSyntaxLine<'_>> for Vec<(String, Color, bool)> {
    fn from(input: EditorSyntaxLine<'_>) -> Self {
        let line = input.line;
        let palette = input.palette;
        let trimmed = line.trim_start();
        if trimmed.starts_with("#[") {
            return vec![(line.to_string(), Color::from(palette.gold), false)];
        }
        let mut spans = Vec::new();
        let mut chars = line.char_indices().peekable();
        while let Some(&(start, ch)) = chars.peek() {
            if ch == '"' {
                chars.next();
                let mut end = line.len();
                while let Some((idx, c)) = chars.next() {
                    if c == '\\' {
                        chars.next();
                    } else if c == '"' {
                        end = idx + 1;
                        break;
                    }
                }
                if let Some(slice) = line.get(start..end) {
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
                let word = line.get(start..end).unwrap_or_default();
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
                if let Some(slice) = line.get(start..end) {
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
                if let Some(slice) = line.get(start..end) {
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
    let palette = use_tui_palette();
    let bg_surface = Color::from(palette.header);
    let bg_panel = Color::from(palette.bg);
    let bg_active = Color::from(palette.surface);
    let fg_primary = Color::from(palette.fg);
    let fg_muted = Color::from(palette.muted);
    let fg_accent = Color::from(palette.primary);
    let fg_green = Color::from(palette.green);
    let fg_yellow = Color::from(palette.gold);
    let badge_fg = if bool::from(palette) {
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
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: bg_panel,
            fg: fg_primary,
            on_key: move |key: TuiKeyEvent| {
                if let Ok((encoded, ctrl)) = <(String, bool)>::try_from(EncodedKey(key)) {
                    let _ = send(&EditorTuiKeyRequest { key: encoded, ctrl });
                }
            },
            View {
                direction: Direction::Row,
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
                direction: Direction::Row,
                width: Val::Percent(100.0),
                flex_grow: 1.0,
                if state.sidebar_open {
                    View {
                        direction: Direction::Column,
                        width: Val::Px(22.0),
                        height: Val::Percent(100.0),
                        bg: bg_surface,
                        padding: EdgeInsets::from(1),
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
                    direction: Direction::Column,
                    flex_grow: 1.0,
                    height: Val::Percent(100.0),
                    bg: bg_panel,
                    padding: EdgeInsets::from(1),
                    for (idx, line) in visible_lines {
                        {
                            let row_bg = if idx == state.cursor_line { bg_active } else { bg_panel };
                            let spans = if state.active_file.ends_with(".rs") {
                                Vec::from(EditorSyntaxLine {
                                    line: &line,
                                    palette,
                                })
                            } else {
                                vec![(line, fg_primary, false)]
                            };
                            rsx! {
                                View {
                                    key: "{idx}",
                                    direction: Direction::Row,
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
                direction: Direction::Row,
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
