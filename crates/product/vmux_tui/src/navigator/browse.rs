use crate::driver::io::TuiFs;
use crate::render::SanitizedTerminalText;

use super::actions::NavigatorActions;
use super::{DirRow, FileNavigator};

pub(super) struct NavigatorBrowse<'a>(pub(super) &'a FileNavigator);

impl<'a> NavigatorBrowse<'a> {
    pub(super) fn selected_entry(self) -> Option<&'a DirRow> {
        let visible = NavigatorActions(self.0).visible_indices();
        let idx = *visible.get(self.0.selected)?;
        self.0.entries.get(idx)
    }
}

pub(super) struct NavigatorBrowseMut<'a>(pub(super) &'a mut FileNavigator);

impl NavigatorBrowseMut<'_> {
    pub(super) fn reload(self, select_name: Option<&str>) {
        self.0.entries = TuiFs::list_dir(&self.0.current_dir, self.0.show_hidden);
        self.0.parent_entries = self
            .0
            .current_dir
            .parent()
            .map(|p| TuiFs::list_dir(p, self.0.show_hidden))
            .unwrap_or_default();
        let visible = NavigatorActions(self.0).visible_indices();
        self.0.selected = select_name
            .and_then(|name| {
                visible
                    .iter()
                    .position(|&idx| self.0.entries.get(idx).is_some_and(|e| e.0 == name))
            })
            .unwrap_or(0);
        self.0.scroll = 0;
        NavigatorBrowseMut(self.0).refresh_preview();
    }

    pub(super) fn move_selection(self, delta: isize) {
        let len = NavigatorActions(self.0).visible_indices().len();
        if len == 0 {
            self.0.selected = 0;
            return;
        }
        let next = (self.0.selected as isize + delta).clamp(0, len as isize - 1) as usize;
        if next != self.0.selected {
            self.0.selected = next;
            NavigatorBrowseMut(self.0).refresh_preview();
        }
    }

    pub(super) fn refresh_preview(self) {
        let Some((_, path, is_dir)) = NavigatorBrowse(self.0).selected_entry().cloned() else {
            self.0.preview_lines = vec!["(empty directory)".to_owned()];
            self.0.preview_is_dir = false;
            return;
        };
        if is_dir {
            self.0.preview_is_dir = true;
            let children = TuiFs::list_dir(&path, self.0.show_hidden);
            if children.is_empty() {
                self.0.preview_lines = vec!["(empty directory)".to_owned()];
            } else {
                self.0.preview_lines = children
                    .into_iter()
                    .take(64)
                    .map(|(name, _, child_dir)| {
                        let clean = SanitizedTerminalText(&name).clean();
                        if child_dir {
                            format!("{clean}/")
                        } else {
                            clean
                        }
                    })
                    .collect();
            }
        } else {
            self.0.preview_is_dir = false;
            self.0.preview_lines = TuiFs::read_preview(&path, 48);
        }
    }
}
