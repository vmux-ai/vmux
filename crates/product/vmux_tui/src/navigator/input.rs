use std::path::PathBuf;

use bevy::ecs::system::SystemParam;
use bevy::prelude::{Entity, Query};
use vmux_job::Job;

use crate::input::CsiInput;
use crate::platform::{Host, TuiPlatform};
use crate::render::HitMap;

use super::actions::NavigatorNavigation;
use super::browse::{CheckDir, NavigatorSnapshot};
use super::{FileNavigator, NavigatorAction, NavigatorMode};

impl FileNavigator {
    pub fn open(start_dir: PathBuf, mode: NavigatorMode) -> Self {
        let dir = if CheckDir(start_dir.clone()).run() {
            start_dir
        } else if let Some(parent) = start_dir
            .parent()
            .filter(|p| CheckDir(p.to_path_buf()).run())
        {
            parent.to_path_buf()
        } else {
            Host::home_dir()
        };
        let snap = NavigatorSnapshot::load(&dir, false, "", None);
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

#[derive(SystemParam)]
pub struct NavigatorPointerInput<'w, 's> {
    pub(crate) navigators: Query<'w, 's, (Entity, &'static mut FileNavigator)>,
}

impl NavigatorPointerInput<'_, '_> {
    pub fn handle_scroll(&mut self, delta: i32) -> bool {
        let Ok((_, mut nav)) = self.navigators.single_mut() else {
            return false;
        };
        NavigatorNavigation::move_selection(&mut nav, if delta < 0 { -3 } else { 3 });
        true
    }

    pub fn handle_click(
        &mut self,
        col: u16,
        row: u16,
        hits: &HitMap,
    ) -> Option<(Entity, Option<NavigatorAction>)> {
        let Ok((entity, mut nav)) = self.navigators.single_mut() else {
            return None;
        };
        if let Some(modal) = hits.nav_modal_rect
            && !modal.contains(col, row)
        {
            return Some((entity, Some(NavigatorAction::Close)));
        }
        for &(y, parent_idx) in &hits.nav_parent_rows {
            if y == row && col < hits.nav_center_x {
                if let Some((_, path, is_dir)) = nav.parent_entries.get(parent_idx)
                    && *is_dir
                {
                    nav.current_dir = path.clone();
                    nav.filter.clear();
                    NavigatorNavigation::reload(&mut nav, None);
                }
                return Some((entity, None));
            }
        }
        for &(y, vis_idx) in &hits.nav_center_rows {
            if y == row && col >= hits.nav_center_x && col < hits.nav_preview_x {
                if vis_idx == nav.selected {
                    return Some((entity, NavigatorNavigation::enter(&mut nav)));
                }
                nav.selected = vis_idx;
                NavigatorNavigation::refresh_preview(&mut nav);
                return Some((entity, None));
            }
        }
        Some((entity, None))
    }

    pub(super) fn apply_filter_key(
        nav: &mut FileNavigator,
        bytes: &[u8],
    ) -> (usize, Option<NavigatorAction>) {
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
            NavigatorNavigation::refresh_preview(nav);
        }
        (consumed, None)
    }
}
