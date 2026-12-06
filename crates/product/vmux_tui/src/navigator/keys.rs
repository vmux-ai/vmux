use crate::driver::io::TuiFs;

use super::{FileNavigator, NavigatorAction};

impl FileNavigator {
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
            [0x1b, b'[', rest @ ..] => {
                let params = rest
                    .iter()
                    .take_while(|&&byte| (0x20..=0x3f).contains(&byte))
                    .count();
                let len = if rest
                    .get(params)
                    .is_some_and(|byte| (0x40..=0x7e).contains(byte))
                {
                    params + 3
                } else {
                    params + 2
                };
                (len, None)
            }
            [0x1b, b'O', _, ..] => (3, None),
            [0x1b, ..] | [b'q', ..] => (1, Some(NavigatorAction::Close)),
            [b'k', ..] | [0x10, ..] => {
                self.move_selection(-1);
                (1, None)
            }
            [b'j', ..] | [0x0e, ..] => {
                self.move_selection(1);
                (1, None)
            }
            [b'h', ..] | [0x7f, ..] | [0x08, ..] => {
                self.go_parent();
                (1, None)
            }
            [b'l', ..] => {
                self.enter_selected();
                (1, None)
            }
            [b'g', ..] => {
                self.selected = 0;
                self.scroll = 0;
                self.refresh_preview();
                (1, None)
            }
            [b'G', ..] => {
                let len = self.visible_indices().len();
                if len > 0 {
                    self.selected = len - 1;
                    self.refresh_preview();
                }
                (1, None)
            }
            [b'.', ..] => {
                self.show_hidden = !self.show_hidden;
                let keep = self.selected_entry().map(|e| e.0.clone());
                self.reload(keep.as_deref());
                (1, None)
            }
            [b'~', ..] => {
                self.current_dir = TuiFs::home_dir();
                self.filter.clear();
                self.reload(None);
                (1, None)
            }
            [b'/', ..] => {
                self.filtering = true;
                (1, None)
            }
            [b' ', ..] | [b's', ..] => (1, Some(self.confirm_current_dir())),
            [b'p', ..] => (1, Some(NavigatorAction::ActivateProject(self.target_dir()))),
            [b'c', ..] => (1, Some(NavigatorAction::CdTerminal(self.target_dir()))),
            [b'\r', ..] | [b'\n', ..] => (1, self.handle_enter()),
            _ => (1, None),
        }
    }

    pub fn handle_scroll(&mut self, delta: i32) {
        let step = if delta < 0 { -3 } else { 3 };
        self.move_selection(step);
    }
}
