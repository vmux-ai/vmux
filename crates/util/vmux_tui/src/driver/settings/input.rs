use serde_json::json;
use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;
use crate::settings::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

impl SettingsModal {
    pub fn open() -> Self {
        Self {
            section_index: 0,
            row_index: 0,
            row_scroll: 0,
            focus: FocusColumn::Sections,
            adjusting: false,
            searching: false,
            search_query: String::new(),
            editing: None,
        }
    }

    pub fn close_requested_on_key(
        &mut self,
        bytes: &[u8],
        state: &SettingsUiState,
    ) -> (usize, bool, Option<SettingsMutation>) {
        if self.searching {
            return self.handle_search_key(bytes);
        }
        if self.editing.is_some() {
            return self.handle_edit_key(bytes);
        }
        let rows = self.current_rows(state);
        self.clamp_indices(state.sections.len(), &rows);
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                self.move_vertical(-1, state, &rows);
                (3, false, None)
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                self.move_vertical(1, state, &rows);
                (3, false, None)
            }
            [0x1b, b'[' | b'O', b'C', ..] => (3, false, self.handle_horizontal(1, &rows)),
            [0x1b, b'[' | b'O', b'D', ..] => (3, false, self.handle_horizontal(-1, &rows)),
            [0x1b] if self.adjusting => {
                self.adjusting = false;
                (1, false, None)
            }
            [0x1b] | [b'q'] => (1, true, None),
            [b'\t'] => {
                self.adjusting = false;
                self.focus = match self.focus {
                    FocusColumn::Sections => FocusColumn::Fields,
                    FocusColumn::Fields => FocusColumn::Sections,
                };
                if self.focus == FocusColumn::Fields {
                    self.select_first_interactive(&rows);
                }
                (1, false, None)
            }
            [b'h'] => (1, false, self.handle_horizontal(-1, &rows)),
            [b'l'] => (1, false, self.handle_horizontal(1, &rows)),
            [b'k'] | [0x10] => {
                self.move_vertical(-1, state, &rows);
                (1, false, None)
            }
            [b'j'] | [0x0e] => {
                self.move_vertical(1, state, &rows);
                (1, false, None)
            }
            [b'/'] => {
                self.adjusting = false;
                self.searching = true;
                (1, false, None)
            }
            [b'e'] => (1, false, self.start_inline_edit(&rows)),
            [b'\r'] | [b'\n'] | [b' '] => (1, false, self.activate_current(&rows)),
            [byte, ..]
                if self.adjusting && matches!(byte, b'0'..=b'9' | b'.' | b'-' | 0x7f | 0x08) =>
            {
                self.begin_number_typing(&rows, *byte);
                (1, false, None)
            }
            _ => (1, false, None),
        }
    }

    pub fn handle_scroll(&mut self, delta: i32, state: &SettingsUiState) {
        let rows = self.current_rows(state);
        self.clamp_indices(state.sections.len(), &rows);
        if self.focus == FocusColumn::Sections {
            self.move_vertical(if delta < 0 { -1 } else { 1 }, state, &rows);
        } else {
            let step = if delta < 0 { -3 } else { 3 };
            self.move_row(step, state, &rows);
        }
    }

    pub fn handle_click(
        &mut self,
        col: u16,
        row: u16,
        hits: &HitMap,
        state: &SettingsUiState,
    ) -> (bool, Option<SettingsMutation>) {
        if let Some(modal) = hits.settings_modal_rect
            && !modal.contains(col, row)
        {
            return (true, None);
        }
        for &(y, section_idx) in &hits.settings_section_rows {
            if y == row && col < hits.settings_split_x {
                self.section_index = section_idx;
                self.row_index = 0;
                self.row_scroll = 0;
                self.editing = None;
                self.adjusting = false;
                self.focus = FocusColumn::Sections;
                let rows = self.current_rows(state);
                self.select_first_interactive(&rows);
                return (false, None);
            }
        }
        for &(y, row_idx) in &hits.settings_field_rows {
            if y == row && col >= hits.settings_split_x {
                let same_row = self.focus == FocusColumn::Fields && self.row_index == row_idx;
                self.focus = FocusColumn::Fields;
                self.row_index = row_idx;
                self.editing = None;
                let rows = self.current_rows(state);
                return (false, self.click_row(&rows, same_row));
            }
        }
        (false, None)
    }

    fn handle_search_key(&mut self, bytes: &[u8]) -> (usize, bool, Option<SettingsMutation>) {
        match bytes {
            [0x1b] => {
                self.searching = false;
                if self.search_query.is_empty() {
                    return (1, false, None);
                }
                self.search_query.clear();
                self.section_index = 0;
                self.row_index = 0;
                self.row_scroll = 0;
                (
                    1,
                    false,
                    Some(SettingsMutation::Filter {
                        query: String::new(),
                    }),
                )
            }
            [b'\r'] | [b'\n'] => {
                self.searching = false;
                (1, false, None)
            }
            [0x15] => {
                self.search_query.clear();
                self.section_index = 0;
                self.row_index = 0;
                self.row_scroll = 0;
                (
                    1,
                    false,
                    Some(SettingsMutation::Filter {
                        query: String::new(),
                    }),
                )
            }
            [0x7f] | [0x08] => {
                self.search_query.pop();
                self.section_index = 0;
                self.row_index = 0;
                self.row_scroll = 0;
                (
                    1,
                    false,
                    Some(SettingsMutation::Filter {
                        query: self.search_query.clone(),
                    }),
                )
            }
            [byte, ..] if (0x20..=0x7e).contains(byte) => {
                self.search_query.push(*byte as char);
                self.section_index = 0;
                self.row_index = 0;
                self.row_scroll = 0;
                (
                    1,
                    false,
                    Some(SettingsMutation::Filter {
                        query: self.search_query.clone(),
                    }),
                )
            }
            _ => (1, false, None),
        }
    }

    fn handle_edit_key(&mut self, bytes: &[u8]) -> (usize, bool, Option<SettingsMutation>) {
        match bytes {
            [0x1b] => {
                self.editing = None;
                (1, false, None)
            }
            [b'\r'] | [b'\n'] => {
                let mutation = self
                    .editing
                    .take()
                    .map(|(path, draft)| SettingsMutation::Edit { path, draft });
                (1, false, mutation)
            }
            [0x15] => {
                if let Some((_, draft)) = &mut self.editing {
                    draft.clear();
                }
                (1, false, None)
            }
            [0x7f] | [0x08] => {
                if let Some((_, draft)) = &mut self.editing {
                    draft.pop();
                }
                (1, false, None)
            }
            [byte, ..] if (0x20..=0x7e).contains(byte) => {
                if let Some((_, draft)) = &mut self.editing {
                    draft.push(*byte as char);
                }
                (1, false, None)
            }
            _ => (1, false, None),
        }
    }

    fn move_vertical(&mut self, delta: isize, state: &SettingsUiState, rows: &[SettingsRow]) {
        self.adjusting = false;
        let section_count = state.sections.len();
        match self.focus {
            FocusColumn::Sections => {
                if section_count == 0 {
                    return;
                }
                let next = (self.section_index as isize + delta).rem_euclid(section_count as isize)
                    as usize;
                self.section_index = next;
                self.row_index = 0;
                self.row_scroll = 0;
            }
            FocusColumn::Fields => self.move_row(delta, state, rows),
        }
    }

    fn select_first_interactive(&mut self, rows: &[SettingsRow]) {
        if rows
            .get(self.row_index)
            .is_some_and(SettingsRow::is_selectable)
        {
            return;
        }
        if let Some(pos) = rows.iter().position(SettingsRow::is_selectable) {
            self.row_index = pos;
        } else {
            self.row_index = 0;
        }
    }

    fn move_row(&mut self, delta: isize, state: &SettingsUiState, rows: &[SettingsRow]) {
        self.adjusting = false;
        let step = if delta < 0 { -1isize } else { 1isize };
        let steps = delta.unsigned_abs();
        let mut idx = if rows.is_empty() {
            -1isize
        } else {
            self.row_index.min(rows.len() - 1) as isize
        };
        let mut spilled = false;
        for _ in 0..steps {
            let mut candidate = idx + step;
            while candidate >= 0
                && (candidate as usize) < rows.len()
                && !rows[candidate as usize].is_selectable()
            {
                candidate += step;
            }
            if candidate >= 0 && (candidate as usize) < rows.len() {
                idx = candidate;
            } else {
                spilled = true;
                break;
            }
        }
        if !spilled && idx >= 0 {
            self.row_index = idx as usize;
            return;
        }
        let section_count = state.sections.len();
        if section_count <= 1 {
            if idx >= 0 {
                self.row_index = idx as usize;
            }
            return;
        }
        let mut next_section = self.section_index as isize + step;
        while next_section >= 0 && (next_section as usize) < section_count {
            let candidate_rows = self.rows_for_section(state, next_section as usize);
            let target = if step > 0 {
                candidate_rows.iter().position(SettingsRow::is_selectable)
            } else {
                candidate_rows.iter().rposition(SettingsRow::is_selectable)
            };
            if let Some(pos) = target {
                self.section_index = next_section as usize;
                self.row_index = pos;
                self.row_scroll = if step > 0 { 0 } else { pos };
                return;
            }
            next_section += step;
        }
        if idx >= 0 {
            self.row_index = idx as usize;
        }
    }

    fn handle_horizontal(
        &mut self,
        delta: isize,
        rows: &[SettingsRow],
    ) -> Option<SettingsMutation> {
        if self.focus == FocusColumn::Sections {
            if delta > 0 {
                self.focus = FocusColumn::Fields;
                self.select_first_interactive(rows);
            }
            return None;
        }
        if !self.adjusting {
            if delta < 0 {
                self.focus = FocusColumn::Sections;
            }
            return None;
        }
        let row = rows.get(self.row_index)?;
        Self::step_row(row, delta)
    }

    fn step_row(row: &SettingsRow, delta: isize) -> Option<SettingsMutation> {
        match row {
            SettingsRow::Toggle { path, value, .. } => Some(SettingsMutation::Update {
                path: path.clone(),
                value: json!(!*value),
            }),
            SettingsRow::Select {
                path,
                value,
                options,
                ..
            } => Self::step_select(path, value, options, delta),
            SettingsRow::ColorScheme { path, value, .. } => {
                Self::step_color_scheme(path, value, delta)
            }
            SettingsRow::Number {
                path,
                value,
                step,
                integer,
                ..
            } => Self::step_number(path, value, *step, *integer, delta),
            _ => None,
        }
    }

    fn start_inline_edit(&mut self, rows: &[SettingsRow]) -> Option<SettingsMutation> {
        if self.focus != FocusColumn::Fields {
            return None;
        }
        let row = rows.get(self.row_index)?;
        match row {
            SettingsRow::Number {
                path,
                value,
                integer,
                ..
            } => {
                self.adjusting = false;
                self.editing = Some((path.clone(), Self::format_number(value, *integer)));
            }
            SettingsRow::Text { path, value, .. } => {
                self.adjusting = false;
                self.editing = Some((path.clone(), value.clone()));
            }
            _ => {}
        }
        None
    }

    fn begin_number_typing(&mut self, rows: &[SettingsRow], byte: u8) {
        let Some(SettingsRow::Number {
            path,
            value,
            integer,
            ..
        }) = rows.get(self.row_index)
        else {
            return;
        };
        self.adjusting = false;
        let mut draft = if matches!(byte, 0x7f | 0x08) {
            let mut text = Self::format_number(value, *integer);
            text.pop();
            text
        } else {
            String::from(byte as char)
        };
        if *integer && draft == "." {
            draft.clear();
        }
        self.editing = Some((path.clone(), draft));
    }

    pub(super) fn is_path_field(path: &str, value: &str) -> bool {
        let last = path.rsplit('.').next().unwrap_or(path);
        matches!(
            last,
            "path" | "directory" | "dir" | "startup_dir" | "cwd" | "root" | "folder"
        ) || value.starts_with('/')
            || value.starts_with("~/")
    }

    fn activate_current(&mut self, rows: &[SettingsRow]) -> Option<SettingsMutation> {
        if self.focus == FocusColumn::Sections {
            self.focus = FocusColumn::Fields;
            self.select_first_interactive(rows);
            return None;
        }
        if self.adjusting {
            self.adjusting = false;
            return None;
        }
        let row = rows.get(self.row_index)?;
        match row {
            SettingsRow::Toggle { path, value, .. } => Some(SettingsMutation::Update {
                path: path.clone(),
                value: json!(!*value),
            }),
            SettingsRow::Select { .. }
            | SettingsRow::ColorScheme { .. }
            | SettingsRow::Number { .. } => {
                self.adjusting = true;
                None
            }
            SettingsRow::Text { path, value, .. } if Self::is_path_field(path, value) => {
                Some(SettingsMutation::OpenPathPicker {
                    path: path.clone(),
                    current: value.clone(),
                })
            }
            SettingsRow::Text { path, value, .. } => {
                self.editing = Some((path.clone(), value.clone()));
                None
            }
            SettingsRow::Heading { .. }
            | SettingsRow::ReadOnly { .. }
            | SettingsRow::Binding { .. } => None,
        }
    }

    fn click_row(&mut self, rows: &[SettingsRow], same_row: bool) -> Option<SettingsMutation> {
        let row = rows.get(self.row_index)?;
        match row {
            SettingsRow::Select { .. }
            | SettingsRow::ColorScheme { .. }
            | SettingsRow::Number { .. } => {
                if same_row {
                    self.adjusting = !self.adjusting;
                } else {
                    self.adjusting = false;
                }
                None
            }
            _ => {
                self.adjusting = false;
                self.activate_current(rows)
            }
        }
    }
}
