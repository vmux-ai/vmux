use crate::driver::io::TuiFs;

use super::{DirRow, FileNavigator};

impl FileNavigator {
    pub(super) fn reload(&mut self, select_name: Option<&str>) {
        self.entries = TuiFs::list_dir(&self.current_dir, self.show_hidden);
        self.parent_entries = self
            .current_dir
            .parent()
            .map(|p| TuiFs::list_dir(p, self.show_hidden))
            .unwrap_or_default();
        let visible = self.visible_indices();
        self.selected = select_name
            .and_then(|name| {
                visible
                    .iter()
                    .position(|&idx| self.entries.get(idx).is_some_and(|e| e.0 == name))
            })
            .unwrap_or(0);
        self.scroll = 0;
        self.refresh_preview();
    }

    pub(super) fn move_selection(&mut self, delta: isize) {
        let len = self.visible_indices().len();
        if len == 0 {
            self.selected = 0;
            return;
        }
        let next = (self.selected as isize + delta).clamp(0, len as isize - 1) as usize;
        if next != self.selected {
            self.selected = next;
            self.refresh_preview();
        }
    }

    pub(super) fn selected_entry(&self) -> Option<&DirRow> {
        let visible = self.visible_indices();
        let idx = *visible.get(self.selected)?;
        self.entries.get(idx)
    }

    pub(super) fn refresh_preview(&mut self) {
        let Some((_, path, is_dir)) = self.selected_entry().cloned() else {
            self.preview_lines = vec!["(empty directory)".to_owned()];
            self.preview_is_dir = false;
            return;
        };
        if is_dir {
            self.preview_is_dir = true;
            let children = TuiFs::list_dir(&path, self.show_hidden);
            if children.is_empty() {
                self.preview_lines = vec!["(empty directory)".to_owned()];
            } else {
                self.preview_lines = children
                    .into_iter()
                    .take(64)
                    .map(
                        |(name, _, child_dir)| {
                            if child_dir { format!("{name}/") } else { name }
                        },
                    )
                    .collect();
            }
        } else {
            self.preview_is_dir = false;
            self.preview_lines = TuiFs::read_preview(&path, 48);
        }
    }
}
