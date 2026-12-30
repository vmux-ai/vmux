use std::path::PathBuf;

use crate::input::CsiInput;
use crate::platform::HomeDir;

use super::actions::NavigatorNavigation;
use super::browse::NavigatorListing;
use super::{DirRow, FileNavigator, NavigatorAction};

pub struct NavigatorKeyInput<'a>(pub &'a [u8], pub &'a mut FileNavigator);

impl From<NavigatorKeyInput<'_>> for (usize, Option<NavigatorAction>) {
    fn from(mut input: NavigatorKeyInput<'_>) -> Self {
        if input.1.filtering {
            return Self::from(&mut input);
        }
        let NavigatorKeyInput(bytes, nav) = input;
        let (byte, consumed) = match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => (b'k', 3),
            [0x1b, b'[' | b'O', b'B', ..] => (b'j', 3),
            [0x1b, b'[' | b'O', b'C', ..] => (b'l', 3),
            [0x1b, b'[' | b'O', b'D', ..] => (b'h', 3),
            _ => {
                if let Some(decoded) = Option::<(u8, usize)>::from(CsiInput(bytes)) {
                    decoded
                } else if let Some(len) = Option::<usize>::from(CsiInput(bytes)) {
                    return (len, None);
                } else if matches!(bytes, [0x1b, b'O', _, ..]) {
                    return (3, None);
                } else if let Some(&first) = bytes.first() {
                    (first, 1)
                } else {
                    return (0, None);
                }
            }
        };
        let action = match byte {
            0x1b | b'q' => Some(NavigatorAction::Close),
            b'k' | 0x10 | b'j' | 0x0e => {
                let delta = if matches!(byte, b'k' | 0x10) { -1 } else { 1 };
                let _ = NavigatorAction::try_from(NavigatorNavigation(nav, delta, None));
                None
            }
            b'h' | 0x7f | 0x08 => {
                if let Some(parent) = nav.current_dir.parent() {
                    let prev = nav
                        .current_dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(str::to_owned);
                    nav.current_dir = parent.to_path_buf();
                    nav.filter.clear();
                    let _ = NavigatorAction::try_from(NavigatorNavigation(nav, 0, prev.as_deref()));
                }
                None
            }
            b'l' => {
                if let Some((_, path, true)) =
                    Option::<&DirRow>::from(NavigatorListing::from(&*nav)).cloned()
                {
                    nav.current_dir = path;
                    nav.filter.clear();
                    let _ = NavigatorAction::try_from(NavigatorNavigation(nav, 0, None));
                }
                None
            }
            b'g' => {
                nav.selected = 0;
                nav.scroll = 0;
                let _ = NavigatorAction::try_from((nav, ()));
                None
            }
            b'G' => {
                let len = Vec::<usize>::from(NavigatorListing::from(&*nav)).len();
                if len > 0 {
                    nav.selected = len - 1;
                    let _ = NavigatorAction::try_from((nav, ()));
                }
                None
            }
            b'.' => {
                nav.show_hidden = !nav.show_hidden;
                let keep =
                    Option::<&DirRow>::from(NavigatorListing::from(&*nav)).map(|e| e.0.clone());
                let _ = NavigatorAction::try_from(NavigatorNavigation(nav, 0, keep.as_deref()));
                None
            }
            b'~' => {
                nav.current_dir = HomeDir::from(()).0;
                nav.filter.clear();
                let _ = NavigatorAction::try_from(NavigatorNavigation(nav, 0, None));
                None
            }
            b'/' => {
                nav.filtering = true;
                None
            }
            b' ' | b's' => Some(NavigatorAction::from(&*nav)),
            b'p' => Some(NavigatorAction::ActivateProject(PathBuf::from(
                NavigatorListing::from(&*nav),
            ))),
            b'c' => Some(NavigatorAction::CdTerminal(PathBuf::from(
                NavigatorListing::from(&*nav),
            ))),
            b'\r' | b'\n' => NavigatorAction::try_from(nav).ok(),
            _ => None,
        };
        (consumed, action)
    }
}
