use crate::driver::io::TuiFs;
use crate::input::CsiInput;

use super::actions::{NavigatorActions, NavigatorActionsMut};
use super::browse::{NavigatorBrowse, NavigatorBrowseMut};
use super::input::NavigatorClick;
use super::{FileNavigator, NavigatorAction};

pub struct NavigatorKeys<'a>(pub &'a mut FileNavigator);

impl NavigatorKeys<'_> {
    pub fn handle_key(self, bytes: &[u8]) -> (usize, Option<NavigatorAction>) {
        if self.0.filtering {
            return NavigatorClick(self.0).handle_filter_key(bytes);
        }
        if let Some(dir) = match bytes {
            [0x1b, b'[' | b'O', code @ (b'A' | b'B' | b'C' | b'D'), ..] => Some(*code),
            _ => None,
        } {
            match dir {
                b'A' => NavigatorBrowseMut(self.0).move_selection(-1),
                b'B' => NavigatorBrowseMut(self.0).move_selection(1),
                b'C' => NavigatorActionsMut(self.0).enter_selected(),
                _ => NavigatorActionsMut(self.0).go_parent(),
            }
            return (3, None);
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
        let action = match byte {
            0x1b | b'q' => Some(NavigatorAction::Close),
            b'k' | 0x10 => {
                NavigatorBrowseMut(self.0).move_selection(-1);
                None
            }
            b'j' | 0x0e => {
                NavigatorBrowseMut(self.0).move_selection(1);
                None
            }
            b'h' | 0x7f | 0x08 => {
                NavigatorActionsMut(self.0).go_parent();
                None
            }
            b'l' => {
                NavigatorActionsMut(self.0).enter_selected();
                None
            }
            b'g' => {
                self.0.selected = 0;
                self.0.scroll = 0;
                NavigatorBrowseMut(self.0).refresh_preview();
                None
            }
            b'G' => {
                let len = NavigatorActions(self.0).visible_indices().len();
                if len > 0 {
                    self.0.selected = len - 1;
                    NavigatorBrowseMut(self.0).refresh_preview();
                }
                None
            }
            b'.' => {
                self.0.show_hidden = !self.0.show_hidden;
                let keep = NavigatorBrowse(self.0)
                    .selected_entry()
                    .map(|e| e.0.clone());
                NavigatorBrowseMut(self.0).reload(keep.as_deref());
                None
            }
            b'~' => {
                self.0.current_dir = TuiFs::home_dir();
                self.0.filter.clear();
                NavigatorBrowseMut(self.0).reload(None);
                None
            }
            b'/' => {
                self.0.filtering = true;
                None
            }
            b' ' | b's' => Some(NavigatorActions(self.0).confirm_current_dir()),
            b'p' => Some(NavigatorAction::ActivateProject(
                NavigatorActions(self.0).target_dir(),
            )),
            b'c' => Some(NavigatorAction::CdTerminal(
                NavigatorActions(self.0).target_dir(),
            )),
            b'\r' | b'\n' => NavigatorActionsMut(self.0).handle_enter(),
            _ => None,
        };
        (consumed, action)
    }

    pub fn handle_scroll(self, delta: i32) {
        let step = if delta < 0 { -3 } else { 3 };
        NavigatorBrowseMut(self.0).move_selection(step);
    }
}
