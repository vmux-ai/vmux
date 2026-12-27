use crate::input::CsiInput;
use crate::platform::{Host, TuiPlatform};

use super::actions::NavigatorNavigation;
use super::browse::NavigatorListing;
use super::input::NavigatorPointerInput;
use super::{FileNavigator, NavigatorAction};

pub struct NavigatorKeyInput<'a>(pub &'a [u8]);

impl NavigatorKeyInput<'_> {
    pub fn handle_key(self, nav: &mut FileNavigator) -> (usize, Option<NavigatorAction>) {
        let bytes = self.0;
        if nav.filtering {
            return NavigatorPointerInput::apply_filter_key(nav, bytes);
        }
        if let Some(dir) = match bytes {
            [0x1b, b'[' | b'O', code @ (b'A' | b'B' | b'C' | b'D'), ..] => Some(*code),
            _ => None,
        } {
            match dir {
                b'A' => NavigatorNavigation { delta: -1 }.move_selection(nav),
                b'B' => NavigatorNavigation { delta: 1 }.move_selection(nav),
                b'C' => NavigatorNavigation::enter_selected(nav),
                _ => NavigatorNavigation::go_parent(nav),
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
                NavigatorNavigation { delta: -1 }.move_selection(nav);
                None
            }
            b'j' | 0x0e => {
                NavigatorNavigation { delta: 1 }.move_selection(nav);
                None
            }
            b'h' | 0x7f | 0x08 => {
                NavigatorNavigation::go_parent(nav);
                None
            }
            b'l' => {
                NavigatorNavigation::enter_selected(nav);
                None
            }
            b'g' => {
                nav.selected = 0;
                nav.scroll = 0;
                NavigatorNavigation::refresh_preview(nav);
                None
            }
            b'G' => {
                let len = NavigatorListing::from(&*nav).visible_indices().len();
                if len > 0 {
                    nav.selected = len - 1;
                    NavigatorNavigation::refresh_preview(nav);
                }
                None
            }
            b'.' => {
                nav.show_hidden = !nav.show_hidden;
                let keep = NavigatorListing::from(&*nav)
                    .selected_entry()
                    .map(|e| e.0.clone());
                NavigatorNavigation::reload(nav, keep.as_deref());
                None
            }
            b'~' => {
                nav.current_dir = Host::home_dir();
                nav.filter.clear();
                NavigatorNavigation::reload(nav, None);
                None
            }
            b'/' => {
                nav.filtering = true;
                None
            }
            b' ' | b's' => Some(NavigatorAction::from(&*nav)),
            b'p' => Some(NavigatorAction::ActivateProject(
                NavigatorListing::from(&*nav).target_dir(&nav.current_dir),
            )),
            b'c' => Some(NavigatorAction::CdTerminal(
                NavigatorListing::from(&*nav).target_dir(&nav.current_dir),
            )),
            b'\r' | b'\n' => NavigatorNavigation::enter(nav),
            _ => None,
        };
        (consumed, action)
    }
}
