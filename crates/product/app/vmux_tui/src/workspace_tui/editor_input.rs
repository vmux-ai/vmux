use super::contract::{EditorMode, EditorTuiUiState};
use super::editor::EditorFileLoader;

pub(super) struct EditorKeyHandler<'a>(pub(super) &'a mut EditorTuiUiState);

impl EditorKeyHandler<'_> {
    pub(super) fn apply(mut self, key: &str, ctrl: bool) -> bool {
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
                let () = EditorInsertKey(self.0, key).into();
                false
            }
            EditorMode::Search => {
                let () = EditorSearchKey(self.0, key).into();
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
                let () = EditorColClamped(self.0).into();
            }
            "k" | "Up" => {
                self.0.cursor_line = self.0.cursor_line.saturating_sub(1);
                let () = EditorColClamped(self.0).into();
            }
            "h" | "Left" => self.0.cursor_col = self.0.cursor_col.saturating_sub(1),
            "l" | "Right" => {
                let len = EditorLineChars::from(&*self.0).0;
                self.0.cursor_col = (self.0.cursor_col + 1).min(len);
            }
            "i" => self.0.mode = EditorMode::Insert,
            "a" => {
                let len = EditorLineChars::from(&*self.0).0;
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
                let () = EditorColClamped(self.0).into();
                self.0.dirty = true;
            }
            "/" => {
                self.0.search_query.clear();
                self.0.mode = EditorMode::Search;
            }
            _ => {}
        }
        let () = EditorScrollSynced(self.0).into();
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

struct EditorLineChars(usize);

impl From<&EditorTuiUiState> for EditorLineChars {
    fn from(state: &EditorTuiUiState) -> Self {
        Self(
            state
                .lines
                .get(state.cursor_line)
                .map_or(0, |line| line.chars().count()),
        )
    }
}

struct EditorColClamped<'a>(&'a mut EditorTuiUiState);

impl From<EditorColClamped<'_>> for () {
    fn from(EditorColClamped(state): EditorColClamped<'_>) -> Self {
        state.cursor_col = state.cursor_col.min(EditorLineChars::from(&*state).0);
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
                    state.cursor_col = EditorLineChars::from(&*state).0;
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
