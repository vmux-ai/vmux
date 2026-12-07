use crate::driver::io::TuiFs;
use crate::input::CsiInput;

use super::{FileNavigator, NavigatorAction};

impl FileNavigator {
    pub fn handle_key(&mut self, bytes: &[u8]) -> (usize, Option<NavigatorAction>) {
        if self.filtering {
            return self.handle_filter_key(bytes);
        }
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                self.move_selection(-1);
                return (3, None);
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                self.move_selection(1);
                return (3, None);
            }
            [0x1b, b'[' | b'O', b'C', ..] => {
                self.enter_selected();
                return (3, None);
            }
            [0x1b, b'[' | b'O', b'D', ..] => {
                self.go_parent();
                return (3, None);
            }
            _ => {}
        }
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
            0x1b | b'q' => (consumed, Some(NavigatorAction::Close)),
            b'k' | 0x10 => {
                self.move_selection(-1);
                (consumed, None)
            }
            b'j' | 0x0e => {
                self.move_selection(1);
                (consumed, None)
            }
            b'h' | 0x7f | 0x08 => {
                self.go_parent();
                (consumed, None)
            }
            b'l' => {
                self.enter_selected();
                (consumed, None)
            }
            b'g' => {
                self.selected = 0;
                self.scroll = 0;
                self.refresh_preview();
                (consumed, None)
            }
            b'G' => {
                let len = self.visible_indices().len();
                if len > 0 {
                    self.selected = len - 1;
                    self.refresh_preview();
                }
                (consumed, None)
            }
            b'.' => {
                self.show_hidden = !self.show_hidden;
                let keep = self.selected_entry().map(|e| e.0.clone());
                self.reload(keep.as_deref());
                (consumed, None)
            }
            b'~' => {
                self.current_dir = TuiFs::home_dir();
                self.filter.clear();
                self.reload(None);
                (consumed, None)
            }
            b'/' => {
                self.filtering = true;
                (consumed, None)
            }
            b' ' | b's' => (consumed, Some(self.confirm_current_dir())),
            b'p' => (
                consumed,
                Some(NavigatorAction::ActivateProject(self.target_dir())),
            ),
            b'c' => (
                consumed,
                Some(NavigatorAction::CdTerminal(self.target_dir())),
            ),
            b'\r' | b'\n' => (consumed, self.handle_enter()),
            _ => (consumed, None),
        }
    }

    pub fn handle_scroll(&mut self, delta: i32) {
        let step = if delta < 0 { -3 } else { 3 };
        self.move_selection(step);
    }
}
