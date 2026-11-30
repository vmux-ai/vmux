use std::path::{Path, PathBuf};

use crate::driver::io::TuiFs;
use crate::navigator::{FileNavigator, NavigatorAction, NavigatorMode};
use crate::render::HitMap;

pub(super) type DirRow = (String, PathBuf, bool);

impl FileNavigator {
    pub fn open(start_dir: PathBuf, mode: NavigatorMode) -> Self {
        let dir = if TuiFs::is_dir(&start_dir) {
            start_dir
        } else if let Some(parent) = start_dir.parent().filter(|p| TuiFs::is_dir(p)) {
            parent.to_path_buf()
        } else {
            TuiFs::home_dir()
        };
        let mut nav = Self {
            mode,
            current_dir: dir,
            show_hidden: false,
            filter: String::new(),
            filtering: false,
            parent_entries: Vec::new(),
            entries: Vec::new(),
            selected: 0,
            scroll: 0,
            preview_lines: Vec::new(),
            preview_is_dir: false,
        };
        nav.reload(None);
        nav
    }

    pub fn handle_key(&mut self, bytes: &[u8]) -> (usize, Option<NavigatorAction>) {
        if self.filtering {
            return self.handle_filter_key(bytes);
        }
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                self.move_selection(-1);
                (3, None)
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                self.move_selection(1);
                (3, None)
            }
            [0x1b, b'[' | b'O', b'C', ..] => {
                self.enter_selected();
                (3, None)
            }
            [0x1b, b'[' | b'O', b'D', ..] => {
                self.go_parent();
                (3, None)
            }
            [0x1b] | [b'q'] => (1, Some(NavigatorAction::Close)),
            [b'k'] | [0x10] => {
                self.move_selection(-1);
                (1, None)
            }
            [b'j'] | [0x0e] => {
                self.move_selection(1);
                (1, None)
            }
            [b'h'] | [0x7f] | [0x08] => {
                self.go_parent();
                (1, None)
            }
            [b'l'] => {
                self.enter_selected();
                (1, None)
            }
            [b'g'] => {
                self.selected = 0;
                self.scroll = 0;
                self.refresh_preview();
                (1, None)
            }
            [b'G'] => {
                let len = self.visible_indices().len();
                if len > 0 {
                    self.selected = len - 1;
                    self.refresh_preview();
                }
                (1, None)
            }
            [b'.'] => {
                self.show_hidden = !self.show_hidden;
                let keep = self.selected_entry().map(|e| e.0.clone());
                self.reload(keep.as_deref());
                (1, None)
            }
            [b'~'] => {
                self.current_dir = TuiFs::home_dir();
                self.filter.clear();
                self.reload(None);
                (1, None)
            }
            [b'/'] => {
                self.filtering = true;
                (1, None)
            }
            [b' '] | [b's'] => (1, Some(self.confirm_current_dir())),
            [b'p'] => (1, Some(NavigatorAction::ActivateProject(self.target_dir()))),
            [b'c'] => (1, Some(NavigatorAction::CdTerminal(self.target_dir()))),
            [b'\r'] | [b'\n'] => (1, self.handle_enter()),
            _ => (1, None),
        }
    }

    pub fn handle_scroll(&mut self, delta: i32) {
        let step = if delta < 0 { -3 } else { 3 };
        self.move_selection(step);
    }

    pub fn handle_click(&mut self, col: u16, row: u16, hits: &HitMap) -> Option<NavigatorAction> {
        if let Some(modal) = hits.nav_modal_rect
            && !modal.contains(col, row)
        {
            return Some(NavigatorAction::Close);
        }
        for &(y, parent_idx) in &hits.nav_parent_rows {
            if y == row && col < hits.nav_center_x {
                if let Some((_, path, is_dir)) = self.parent_entries.get(parent_idx)
                    && *is_dir
                {
                    self.current_dir = path.clone();
                    self.filter.clear();
                    self.reload(None);
                }
                return None;
            }
        }
        for &(y, vis_idx) in &hits.nav_center_rows {
            if y == row && col >= hits.nav_center_x && col < hits.nav_preview_x {
                if vis_idx == self.selected {
                    return self.handle_enter();
                }
                self.selected = vis_idx;
                self.refresh_preview();
                return None;
            }
        }
        None
    }

    pub fn shell_quote_path(path: &Path) -> String {
        let raw = path.to_string_lossy();
        let escaped = raw.replace('\'', "'\\''");
        format!("'{escaped}'")
    }

    pub(super) fn visible_indices(&self) -> Vec<usize> {
        if self.filter.is_empty() {
            return (0..self.entries.len()).collect();
        }
        let needle = self.filter.to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.0.to_lowercase().contains(&needle))
            .map(|(i, _)| i)
            .collect()
    }

    fn handle_filter_key(&mut self, bytes: &[u8]) -> (usize, Option<NavigatorAction>) {
        match bytes {
            [0x1b] => {
                self.filtering = false;
                self.filter.clear();
                self.selected = 0;
                self.scroll = 0;
                self.refresh_preview();
                (1, None)
            }
            [b'\r'] | [b'\n'] => {
                self.filtering = false;
                (1, None)
            }
            [0x7f] | [0x08] => {
                self.filter.pop();
                self.selected = 0;
                self.scroll = 0;
                self.refresh_preview();
                (1, None)
            }
            [byte, ..] if (0x20..=0x7e).contains(byte) => {
                self.filter.push(*byte as char);
                self.selected = 0;
                self.scroll = 0;
                self.refresh_preview();
                (1, None)
            }
            _ => (1, None),
        }
    }

    fn handle_enter(&mut self) -> Option<NavigatorAction> {
        let Some((_, path, is_dir)) = self.selected_entry().cloned() else {
            return Some(self.confirm_current_dir());
        };
        if is_dir {
            self.current_dir = path;
            self.filter.clear();
            self.reload(None);
            return None;
        }
        match &self.mode {
            NavigatorMode::PickSettingPath { setting_path } => {
                Some(NavigatorAction::SetSettingPath {
                    setting_path: setting_path.clone(),
                    value: path,
                })
            }
            NavigatorMode::PickProject => {
                Some(NavigatorAction::ActivateProject(self.current_dir.clone()))
            }
            NavigatorMode::Explore => Some(NavigatorAction::CdTerminal(self.current_dir.clone())),
        }
    }

    fn confirm_current_dir(&self) -> NavigatorAction {
        let chosen = self.target_dir();
        match &self.mode {
            NavigatorMode::Explore => NavigatorAction::CdTerminal(chosen),
            NavigatorMode::PickProject => NavigatorAction::ActivateProject(chosen),
            NavigatorMode::PickSettingPath { setting_path } => NavigatorAction::SetSettingPath {
                setting_path: setting_path.clone(),
                value: chosen,
            },
        }
    }

    fn target_dir(&self) -> PathBuf {
        if let Some((_, path, is_dir)) = self.selected_entry()
            && *is_dir
        {
            return path.clone();
        }
        self.current_dir.clone()
    }

    fn enter_selected(&mut self) {
        if let Some((_, path, is_dir)) = self.selected_entry().cloned()
            && is_dir
        {
            self.current_dir = path;
            self.filter.clear();
            self.reload(None);
        }
    }

    fn go_parent(&mut self) {
        let Some(parent) = self.current_dir.parent() else {
            return;
        };
        let prev_name = self
            .current_dir
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned);
        self.current_dir = parent.to_path_buf();
        self.filter.clear();
        self.reload(prev_name.as_deref());
    }

    fn reload(&mut self, select_name: Option<&str>) {
        self.entries = TuiFs::list_dir(&self.current_dir, self.show_hidden);
        self.parent_entries = self
            .current_dir
            .parent()
            .map(|p| TuiFs::list_dir(p, self.show_hidden))
            .unwrap_or_default();
        self.selected = select_name
            .and_then(|name| self.entries.iter().position(|e| e.0 == name))
            .unwrap_or(0);
        self.scroll = 0;
        self.refresh_preview();
    }

    fn move_selection(&mut self, delta: isize) {
        let len = self.visible_indices().len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        let next = (self.selected as isize + delta).clamp(0, len as isize - 1) as usize;
        if next != self.selected {
            self.selected = next;
            self.refresh_preview();
        }
    }

    fn selected_entry(&self) -> Option<&DirRow> {
        let visible = self.visible_indices();
        let idx = *visible.get(self.selected)?;
        self.entries.get(idx)
    }

    fn refresh_preview(&mut self) {
        let Some((_, path, is_dir)) = self.selected_entry().cloned() else {
            self.preview_lines = vec!["(empty directory)".to_owned()];
            self.preview_is_dir = false;
            return;
        };
        if is_dir {
            self.preview_is_dir = true;
            let children = TuiFs::list_dir(&path, self.show_hidden);
            if children.is_empty() {
                self.preview_lines = vec!["(empty directory)".to_owned()];
            } else {
                self.preview_lines = children
                    .into_iter()
                    .take(64)
                    .map(
                        |(name, _, child_dir)| {
                            if child_dir { format!("{name}/") } else { name }
                        },
                    )
                    .collect();
            }
        } else {
            self.preview_is_dir = false;
            self.preview_lines = TuiFs::read_preview(&path, 48);
        }
    }
}
