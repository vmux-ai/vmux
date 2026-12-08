use super::*;

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(super) fn resolve_motion(&self, from: usize, motion: Motion) -> usize {
        match motion {
            Motion::SearchNext { reverse } => self.search_step(from, reverse).unwrap_or(from),
            _ => self.motion().resolve(from, motion).unwrap_or(from),
        }
    }

    pub(super) fn motion(&self) -> MotionResolver<'w> {
        MotionResolver::new(
            self.buffer,
            &self.viewport.fold_view,
            self.viewport.rows,
            self.viewport.top_row,
        )
    }

    pub(super) fn normal_cursor_target(&self, at: usize) -> usize {
        self.motion().normal_cursor_target(at)
    }

    pub(super) fn first_non_blank(&self, from: usize) -> usize {
        self.motion().first_non_blank(from)
    }

    pub(super) fn word_prev(&self, from: usize, big: bool) -> usize {
        self.motion().word_prev(from, big)
    }

    pub(super) fn try_resolve_motion_n(&self, from: usize, m: Motion, n: usize) -> Option<usize> {
        match m {
            Motion::FindChar { ch, forward, till } => {
                self.motion().find_char(from, ch, forward, till, n.max(1))
            }
            Motion::MatchPair => self.motion().resolve(from, m),
            Motion::SearchNext { reverse } => {
                let mut at = from;
                for _ in 0..n.max(1) {
                    at = self.search_step(at, reverse)?;
                }
                Some(at)
            }
            _ => Some(self.resolve_motion_n(from, m, n)),
        }
    }

    pub(super) fn resolve_motion_n(&self, from: usize, m: Motion, n: usize) -> usize {
        if let Motion::FindChar { ch, forward, till } = m {
            return self
                .motion()
                .find_char(from, ch, forward, till, n.max(1))
                .unwrap_or(from);
        }
        let mut at = from;
        for _ in 0..n.max(1) {
            let next = self.resolve_motion(at, m);
            if next == at {
                break;
            }
            at = next;
        }
        at
    }

    pub fn autoscroll(&self, top: u32, rows: u16) -> Option<u32> {
        if rows == 0 {
            return None;
        }
        let (line, _) = crate::host::edit::buffer::TextBufferOps(self.buffer)
            .char_to_coords(self.primary().head);
        let line = line as u32;
        if line < top {
            Some(line)
        } else if line >= top + rows as u32 {
            Some(line + 1 - rows as u32)
        } else {
            None
        }
    }

    pub fn autoscroll_rows(
        &self,
        top: u32,
        rows: u16,
        folds: &crate::fold::FoldState,
    ) -> Option<u32> {
        if rows == 0 {
            return None;
        }
        let total = crate::host::edit::buffer::TextBufferOps(self.buffer).len_lines() as u32;
        let (line, _) = crate::host::edit::buffer::TextBufferOps(self.buffer)
            .char_to_coords(self.primary().head);
        let row = crate::host::fold::FoldStateOps(folds)
            .view(total)
            .buffer_to_row(line as u32);
        if row < top {
            Some(row)
        } else if row >= top + rows as u32 {
            Some(row + 1 - rows as u32)
        } else {
            None
        }
    }
}

impl EditCoreItem<'_, '_> {
    pub(crate) fn forget_vertical(&mut self) {
        self.memory().preferred_vertical_col = None;
    }

    pub(crate) fn move_caret(&mut self, m: Motion) -> (bool, Option<RegisterValue>) {
        self.break_group();
        self.memory().replaced.clear();
        if m.is_jump() {
            self.push_jump();
        }
        let selection = self.primary();
        let collapse_selection = !self.mode.value.is_visual() && !selection.is_empty();
        let h = if collapse_selection {
            self.memory().preferred_vertical_col = None;
            match m.collapse_to_start() {
                Some(true) => selection.range().start,
                Some(false) => selection.range().end,
                None => self.resolve_motion(selection.head, m),
            }
        } else {
            self.resolve_navigation_motion(selection.head, m)
        };
        if self.mode.value.is_visual() {
            self.set_head(h);
        } else {
            self.place_caret(h);
        }
        (false, None)
    }

    pub(crate) fn select_caret(&mut self, m: Motion) -> (bool, Option<RegisterValue>) {
        self.break_group();
        let h = self.resolve_navigation_motion(self.primary().head, m);
        self.set_head(h);
        (false, None)
    }

    pub(super) fn resolve_navigation_motion(&mut self, from: usize, motion: Motion) -> usize {
        let delta = match motion {
            Motion::Up => Some(-1),
            Motion::Down => Some(1),
            Motion::PageUp => Some(-(self.viewport.rows.max(1) as i64)),
            Motion::PageDown => Some(self.viewport.rows.max(1) as i64),
            _ => None,
        };
        let Some(delta) = delta else {
            self.memory().preferred_vertical_col = None;
            return self.resolve_motion(from, motion);
        };
        let (_, current_col) =
            crate::host::edit::buffer::TextBufferOps(&self.buffer).char_to_coords(from);
        let preferred_col = *self
            .memory()
            .preferred_vertical_col
            .get_or_insert(current_col);
        let (line, _) = crate::host::edit::buffer::TextBufferOps(&self.buffer).char_to_coords(from);
        let target = self.viewport.fold_view.step_rows(line as u32, delta) as usize;
        crate::host::edit::buffer::TextBufferOps(&self.buffer).coords_to_char(target, preferred_col)
    }

    pub(crate) fn set_mode(&mut self, m: EditMode) -> (bool, Option<RegisterValue>) {
        self.break_group();
        self.memory().replaced.clear();
        self.mode.value = m;
        if m == EditMode::Normal {
            self.carets.block_insert = None;
            self.set_caret(self.primary().head);
        }
        (false, None)
    }

    pub(crate) fn swap_selection(&mut self) -> (bool, Option<RegisterValue>) {
        let sel = self.primary();
        self.set_active(Selection {
            anchor: sel.head,
            head: sel.anchor,
        });
        (false, None)
    }
}
