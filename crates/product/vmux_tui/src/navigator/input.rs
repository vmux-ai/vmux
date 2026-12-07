use std::path::PathBuf;

use crate::driver::io::TuiFs;
use crate::input::CsiInput;
use crate::render::HitMap;

use super::{FileNavigator, NavigatorAction, NavigatorMode};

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

    pub(super) fn handle_filter_key(&mut self, bytes: &[u8]) -> (usize, Option<NavigatorAction>) {
        let (byte, consumed) = if let Some(decoded) = CsiInput(bytes).modal_byte() {
            decoded
        } else if let Some(len) = CsiInput(bytes).csi_len() {
            return (len, None);
        } else if matches!(bytes, [0x1b, b'O', _, ..]) {
            return (3, None);
        } else if let Some(&first) = bytes.first() {
            (first, 1)
        } else {
            return (0, None);
        };
        match byte {
            0x1b => {
                self.filtering = false;
                self.filter.clear();
                self.selected = 0;
                self.scroll = 0;
                self.refresh_preview();
                (consumed, None)
            }
            b'\r' | b'\n' => {
                self.filtering = false;
                (consumed, None)
            }
            0x15 => {
                self.filter.clear();
                self.selected = 0;
                self.scroll = 0;
                self.refresh_preview();
                (consumed, None)
            }
            0x7f | 0x08 => {
                self.filter.pop();
                self.selected = 0;
                self.scroll = 0;
                self.refresh_preview();
                (consumed, None)
            }
            0x20..=0x7e => {
                self.filter.push(byte as char);
                self.selected = 0;
                self.scroll = 0;
                self.refresh_preview();
                (consumed, None)
            }
            _ => (consumed, None),
        }
    }
}
