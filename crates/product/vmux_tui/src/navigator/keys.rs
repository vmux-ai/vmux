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
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                NavigatorBrowseMut(self.0).move_selection(-1);
                return (3, None);
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                NavigatorBrowseMut(self.0).move_selection(1);
                return (3, None);
            }
            [0x1b, b'[' | b'O', b'C', ..] => {
                NavigatorActionsMut(self.0).enter_selected();
                return (3, None);
            }
            [0x1b, b'[' | b'O', b'D', ..] => {
                NavigatorActionsMut(self.0).go_parent();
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
                NavigatorBrowseMut(self.0).move_selection(-1);
                (consumed, None)
            }
            b'j' | 0x0e => {
                NavigatorBrowseMut(self.0).move_selection(1);
                (consumed, None)
            }
            b'h' | 0x7f | 0x08 => {
                NavigatorActionsMut(self.0).go_parent();
                (consumed, None)
            }
            b'l' => {
                NavigatorActionsMut(self.0).enter_selected();
                (consumed, None)
            }
            b'g' => {
                self.0.selected = 0;
                self.0.scroll = 0;
                NavigatorBrowseMut(self.0).refresh_preview();
                (consumed, None)
            }
            b'G' => {
                let len = NavigatorActions(self.0).visible_indices().len();
                if len > 0 {
                    self.0.selected = len - 1;
                    NavigatorBrowseMut(self.0).refresh_preview();
                }
                (consumed, None)
            }
            b'.' => {
                self.0.show_hidden = !self.0.show_hidden;
                let keep = NavigatorBrowse(self.0)
                    .selected_entry()
                    .map(|e| e.0.clone());
                NavigatorBrowseMut(self.0).reload(keep.as_deref());
                (consumed, None)
            }
            b'~' => {
                self.0.current_dir = TuiFs::home_dir();
                self.0.filter.clear();
                NavigatorBrowseMut(self.0).reload(None);
                (consumed, None)
            }
            b'/' => {
                self.0.filtering = true;
                (consumed, None)
            }
            b' ' | b's' => (
                consumed,
                Some(NavigatorActions(self.0).confirm_current_dir()),
            ),
            b'p' => (
                consumed,
                Some(NavigatorAction::ActivateProject(
                    NavigatorActions(self.0).target_dir(),
                )),
            ),
            b'c' => (
                consumed,
                Some(NavigatorAction::CdTerminal(
                    NavigatorActions(self.0).target_dir(),
                )),
            ),
            b'\r' | b'\n' => (consumed, NavigatorActionsMut(self.0).handle_enter()),
            _ => (consumed, None),
        }
    }

    pub fn handle_scroll(self, delta: i32) {
        let step = if delta < 0 { -3 } else { 3 };
        NavigatorBrowseMut(self.0).move_selection(step);
    }
}
