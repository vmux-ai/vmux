use bevy::ecs::system::SystemParam;
use bevy::prelude::{Entity, Query};

use crate::input::CsiInput;
use crate::platform::{Host, WorkspacePlatform};

use super::actions::NavigatorNavigation;
use super::browse::NavigatorListing;
use super::input::NavigatorPointerInput;
use super::{FileNavigator, NavigatorAction};

#[derive(SystemParam)]
pub struct NavigatorKeyInput<'w, 's> {
    pub(crate) navigators: Query<'w, 's, (Entity, &'static mut FileNavigator)>,
}

impl NavigatorKeyInput<'_, '_> {
    pub fn handle_key(&mut self, bytes: &[u8]) -> Option<(Entity, usize, Option<NavigatorAction>)> {
        let Ok((entity, mut nav)) = self.navigators.single_mut() else {
            return None;
        };
        if nav.filtering {
            let (consumed, action) = NavigatorPointerInput::apply_filter_key(&mut nav, bytes);
            return Some((entity, consumed, action));
        }
        if let Some(dir) = match bytes {
            [0x1b, b'[' | b'O', code @ (b'A' | b'B' | b'C' | b'D'), ..] => Some(*code),
            _ => None,
        } {
            match dir {
                b'A' => NavigatorNavigation::move_selection(&mut nav, -1),
                b'B' => NavigatorNavigation::move_selection(&mut nav, 1),
                b'C' => NavigatorNavigation::enter_selected(&mut nav),
                _ => NavigatorNavigation::go_parent(&mut nav),
            }
            return Some((entity, 3, None));
        }
        let (byte, consumed) = if let Some(decoded) = CsiInput(bytes).modal_byte() {
            decoded
        } else if let Some(len) = CsiInput(bytes).csi_len() {
            return Some((entity, len, None));
        } else if matches!(bytes, [0x1b, b'O', _, ..]) {
            return Some((entity, 3, None));
        } else if let Some(&first) = bytes.first() {
            (first, 1)
        } else {
            return Some((entity, 0, None));
        };
        let action = match byte {
            0x1b | b'q' => Some(NavigatorAction::Close),
            b'k' | 0x10 => {
                NavigatorNavigation::move_selection(&mut nav, -1);
                None
            }
            b'j' | 0x0e => {
                NavigatorNavigation::move_selection(&mut nav, 1);
                None
            }
            b'h' | 0x7f | 0x08 => {
                NavigatorNavigation::go_parent(&mut nav);
                None
            }
            b'l' => {
                NavigatorNavigation::enter_selected(&mut nav);
                None
            }
            b'g' => {
                nav.selected = 0;
                nav.scroll = 0;
                NavigatorNavigation::refresh_preview(&mut nav);
                None
            }
            b'G' => {
                let len = NavigatorListing::from(&*nav).visible_indices().len();
                if len > 0 {
                    nav.selected = len - 1;
                    NavigatorNavigation::refresh_preview(&mut nav);
                }
                None
            }
            b'.' => {
                nav.show_hidden = !nav.show_hidden;
                let keep = NavigatorListing::from(&*nav)
                    .selected_entry()
                    .map(|e| e.0.clone());
                NavigatorNavigation::reload(&mut nav, keep.as_deref());
                None
            }
            b'~' => {
                nav.current_dir = Host::home_dir();
                nav.filter.clear();
                NavigatorNavigation::reload(&mut nav, None);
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
            b'\r' | b'\n' => NavigatorNavigation::enter(&mut nav),
            _ => None,
        };
        Some((entity, consumed, action))
    }
}
