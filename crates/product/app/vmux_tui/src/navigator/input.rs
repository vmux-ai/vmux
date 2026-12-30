use std::path::PathBuf;

use crate::input::CsiInput;
use crate::platform::HomeDir;
use crate::render::HitMap;

use super::actions::NavigatorNavigation;
use super::browse::{DirCheck, NavigatorSnapshot};
use super::keys::NavigatorKeyInput;
use super::{FileNavigator, NavigatorAction, NavigatorMode};

impl From<(PathBuf, NavigatorMode)> for FileNavigator {
    fn from((start_dir, mode): (PathBuf, NavigatorMode)) -> Self {
        let dir = if DirCheck::from(start_dir.as_path()).0 {
            start_dir
        } else if let Some(parent) = start_dir.parent().filter(|p| DirCheck::from(*p).0) {
            parent.to_path_buf()
        } else {
            HomeDir::from(()).0
        };
        let snap = NavigatorSnapshot::from((dir.as_path(), false, "", None));
        Self {
            mode,
            current_dir: dir,
            show_hidden: false,
            filter: String::new(),
            filtering: false,
            parent_entries: snap.parent_entries,
            entries: snap.entries,
            selected: snap.selected,
            scroll: 0,
            preview_lines: snap.preview.lines,
            preview_is_dir: snap.preview.is_dir,
        }
    }
}

pub struct NavigatorPointerInput(pub u16, pub u16);

impl TryFrom<(NavigatorPointerInput, &mut FileNavigator, &HitMap)> for NavigatorAction {
    type Error = ();

    fn try_from(
        (NavigatorPointerInput(col, row), nav, hits): (
            NavigatorPointerInput,
            &mut FileNavigator,
            &HitMap,
        ),
    ) -> Result<Self, Self::Error> {
        if let Some(modal) = hits.nav_modal_rect
            && !(col >= modal.x
                && col < modal.x.saturating_add(modal.w)
                && row >= modal.y
                && row < modal.y.saturating_add(modal.h))
        {
            return Ok(NavigatorAction::Close);
        }
        for &(y, parent_idx) in &hits.nav_parent_rows {
            if y == row && col < hits.nav_center_x {
                if let Some((_, path, is_dir)) = nav.parent_entries.get(parent_idx)
                    && *is_dir
                {
                    nav.current_dir = path.clone();
                    nav.filter.clear();
                    let _ = NavigatorAction::try_from(NavigatorNavigation(nav, 0, None));
                }
                return Err(());
            }
        }
        for &(y, vis_idx) in &hits.nav_center_rows {
            if y == row && col >= hits.nav_center_x && col < hits.nav_preview_x {
                if vis_idx == nav.selected {
                    return NavigatorAction::try_from(nav);
                }
                nav.selected = vis_idx;
                let _ = NavigatorAction::try_from((nav, ()));
                return Err(());
            }
        }
        Err(())
    }
}

impl From<&mut NavigatorKeyInput<'_>> for (usize, Option<NavigatorAction>) {
    fn from(input: &mut NavigatorKeyInput<'_>) -> Self {
        let bytes = input.0;
        let nav = &mut *input.1;
        let (byte, consumed) = if let Some(decoded) = Option::<(u8, usize)>::from(CsiInput(bytes)) {
            decoded
        } else if let Some(len) = Option::<usize>::from(CsiInput(bytes)) {
            return (len, None);
        } else if matches!(bytes, [0x1b, b'O', _, ..]) {
            return (3, None);
        } else if let Some(&first) = bytes.first() {
            (first, 1)
        } else {
            return (0, None);
        };
        let changed = match byte {
            0x1b => {
                nav.filtering = false;
                nav.filter.clear();
                true
            }
            b'\r' | b'\n' => {
                nav.filtering = false;
                false
            }
            0x15 => {
                nav.filter.clear();
                true
            }
            0x7f | 0x08 => {
                nav.filter.pop();
                true
            }
            0x20..=0x7e => {
                nav.filter.push(byte as char);
                true
            }
            _ => false,
        };
        if changed {
            nav.selected = 0;
            nav.scroll = 0;
            let _ = NavigatorAction::try_from((nav, ()));
        }
        (consumed, None)
    }
}
