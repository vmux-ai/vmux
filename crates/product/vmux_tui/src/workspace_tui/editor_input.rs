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
