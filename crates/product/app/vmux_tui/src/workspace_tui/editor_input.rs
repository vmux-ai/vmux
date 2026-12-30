use super::contract::{EditorMode, EditorTuiUiState};
use super::editor::EditorFileLoader;

pub(super) struct EditorKeyHandler<'a>(
    pub(super) &'a mut EditorTuiUiState,
    pub(super) &'a str,
    pub(super) bool,
);

impl From<EditorKeyHandler<'_>> for bool {
    fn from(EditorKeyHandler(state, key, ctrl): EditorKeyHandler<'_>) -> Self {
        if ctrl {
            match key {
                "c" => return true,
                "s" => <()>::from(EditorFileLoader(state, None)),
                "b" => {
                    state.sidebar_open = !state.sidebar_open;
                    state.focus_sidebar &= state.sidebar_open;
                }
                _ => {}
            }
            return false;
        }
        match state.mode {
            EditorMode::Insert => {
                let () = EditorInsertKey(state, key).into();
                return false;
            }
            EditorMode::Search => {
                let () = EditorSearchKey(state, key).into();
                return false;
            }
            EditorMode::Normal => {}
        }
        if key == "q" {
            return true;
        }
        if key == "Tab" && state.sidebar_open {
            state.focus_sidebar = !state.focus_sidebar;
            return false;
        }
        if state.focus_sidebar {
            match key {
                "j" | "Down" if state.selected_file + 1 < state.files.len() => {
                    state.selected_file += 1;
                }
                "k" | "Up" => {
                    state.selected_file = state.selected_file.saturating_sub(1);
                }
                "Enter" => {
                    if let Some(file) = state.files.get(state.selected_file).cloned() {
                        () = <()>::from(EditorFileLoader(state, Some(&file)));
                        state.focus_sidebar = false;
                    }
                }
                _ => {}
            }
            return false;
        }
        let max_line = state.lines.len().saturating_sub(1);
        match key {
            "j" | "Down" => {
                state.cursor_line = (state.cursor_line + 1).min(max_line);
                let () = EditorColClamped(state).into();
            }
            "k" | "Up" => {
                state.cursor_line = state.cursor_line.saturating_sub(1);
                let () = EditorColClamped(state).into();
            }
            "h" | "Left" => state.cursor_col = state.cursor_col.saturating_sub(1),
            "l" | "Right" => {
                let len = state
                    .lines
                    .get(state.cursor_line)
                    .map_or(0, |line| line.chars().count());
                state.cursor_col = (state.cursor_col + 1).min(len);
            }
            "i" => state.mode = EditorMode::Insert,
            "a" => {
                let len = state
                    .lines
                    .get(state.cursor_line)
                    .map_or(0, |line| line.chars().count());
                state.cursor_col = (state.cursor_col + 1).min(len);
                state.mode = EditorMode::Insert;
            }
            "o" => {
                let insert_at = (state.cursor_line + 1).min(state.lines.len());
                state.lines.insert(insert_at, String::new());
                state.cursor_line = insert_at;
                state.cursor_col = 0;
                state.dirty = true;
                state.mode = EditorMode::Insert;
            }
            "d" if state.lines.len() > 1 => {
                state.lines.remove(state.cursor_line);
                state.cursor_line = state.cursor_line.min(state.lines.len() - 1);
                let () = EditorColClamped(state).into();
                state.dirty = true;
            }
            "/" => {
                state.search_query.clear();
                state.mode = EditorMode::Search;
            }
            _ => {}
        }
        let () = EditorScrollSynced(state).into();
        false
    }
}

#[derive(Clone, Copy)]
struct EditorCharByteIndex(usize);

impl From<(&str, usize)> for EditorCharByteIndex {
    fn from((text, char_pos): (&str, usize)) -> Self {
        Self(
            text.char_indices()
                .nth(char_pos)
                .map_or(text.len(), |(byte_idx, _)| byte_idx),
        )
    }
}

struct EditorColClamped<'a>(&'a mut EditorTuiUiState);

impl From<EditorColClamped<'_>> for () {
    fn from(EditorColClamped(state): EditorColClamped<'_>) -> Self {
        let len = state
            .lines
            .get(state.cursor_line)
            .map_or(0, |line| line.chars().count());
        state.cursor_col = state.cursor_col.min(len);
    }
}

struct EditorScrollSynced<'a>(&'a mut EditorTuiUiState);

impl From<EditorScrollSynced<'_>> for () {
    fn from(EditorScrollSynced(state): EditorScrollSynced<'_>) -> Self {
        if state.cursor_line < state.scroll_top {
            state.scroll_top = state.cursor_line;
        } else if state.cursor_line >= state.scroll_top + 22 {
            state.scroll_top = state.cursor_line.saturating_sub(21);
        }
    }
}

struct EditorInsertKey<'a>(&'a mut EditorTuiUiState, &'a str);

impl From<EditorInsertKey<'_>> for () {
    fn from(EditorInsertKey(state, key): EditorInsertKey<'_>) -> Self {
        match key {
            "Escape" => state.mode = EditorMode::Normal,
            "Enter" => {
                let line = state.lines[state.cursor_line].clone();
                let split_byte = EditorCharByteIndex::from((line.as_str(), state.cursor_col)).0;
                let (left, right) = line.split_at(split_byte);
                state.lines[state.cursor_line] = left.to_string();
                state.lines.insert(state.cursor_line + 1, right.to_string());
                state.cursor_line += 1;
                state.cursor_col = 0;
                state.dirty = true;
            }
            "Backspace" => {
                if state.cursor_col > 0 {
                    let line = &mut state.lines[state.cursor_line];
                    let end = EditorCharByteIndex::from((line.as_str(), state.cursor_col)).0;
                    let start = EditorCharByteIndex::from((line.as_str(), state.cursor_col - 1)).0;
                    line.replace_range(start..end, "");
                    state.cursor_col -= 1;
                    state.dirty = true;
                } else if state.cursor_line > 0 {
                    let tail = state.lines.remove(state.cursor_line);
                    state.cursor_line -= 1;
                    state.cursor_col = state
                        .lines
                        .get(state.cursor_line)
                        .map_or(0, |line| line.chars().count());
                    state.lines[state.cursor_line].push_str(&tail);
                    state.dirty = true;
                }
            }
            other if other.chars().count() == 1 => {
                let line = &mut state.lines[state.cursor_line];
                let idx = EditorCharByteIndex::from((line.as_str(), state.cursor_col)).0;
                line.insert_str(idx, other);
                state.cursor_col += 1;
                state.dirty = true;
            }
            _ => {}
        }
        let () = EditorScrollSynced(state).into();
    }
}

struct EditorSearchKey<'a>(&'a mut EditorTuiUiState, &'a str);

impl From<EditorSearchKey<'_>> for () {
    fn from(EditorSearchKey(state, key): EditorSearchKey<'_>) -> Self {
        match key {
            "Escape" => state.mode = EditorMode::Normal,
            "Enter" => {
                let needle = state.search_query.to_ascii_lowercase();
                if !needle.is_empty()
                    && let Some(found) = state
                        .lines
                        .iter()
                        .enumerate()
                        .skip(state.cursor_line + 1)
                        .chain(state.lines.iter().enumerate().take(state.cursor_line + 1))
                        .find(|(_, line)| line.to_ascii_lowercase().contains(&needle))
                        .map(|(idx, _)| idx)
                {
                    state.cursor_line = found;
                    state.cursor_col = 0;
                    let () = EditorScrollSynced(state).into();
                }
                state.mode = EditorMode::Normal;
            }
            "Backspace" => {
                state.search_query.pop();
            }
            other if other.chars().count() == 1 => {
                state.search_query.push_str(other);
            }
            _ => {}
        }
    }
}
