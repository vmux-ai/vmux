use super::*;
use crate::fold::{FoldState, FoldView};

impl<'w> From<&EditCoreReadOnlyItem<'w, '_>> for MotionResolver<'w> {
    fn from(core: &EditCoreReadOnlyItem<'w, '_>) -> Self {
        MotionResolver::new(
            core.buffer,
            &core.viewport.fold_view,
            core.viewport.rows,
            core.viewport.top_row,
        )
    }
}

pub(super) struct ResolvedMotion(pub(super) Option<usize>);

impl From<(&EditCoreReadOnlyItem<'_, '_>, usize, Motion, usize)> for ResolvedMotion {
    fn from(
        (core, from, motion, count): (&EditCoreReadOnlyItem<'_, '_>, usize, Motion, usize),
    ) -> Self {
        let count = count.max(1);
        match motion {
            Motion::FindChar { ch, forward, till } => {
                Self(MotionResolver::from(core).find_char(from, ch, forward, till, count))
            }
            Motion::MatchPair => Self(MotionResolver::from(core).resolve(from, motion)),
            Motion::SearchNext { reverse } => {
                let mut at = from;
                for _ in 0..count {
                    let Some(next) = core.search_step(at, reverse) else {
                        return Self(None);
                    };
                    at = next;
                }
                Self(Some(at))
            }
            _ => {
                let mut at = from;
                for _ in 0..count {
                    let next = core.resolve_motion(at, motion);
                    if next == at {
                        break;
                    }
                    at = next;
                }
                Self(Some(at))
            }
        }
    }
}

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(super) fn resolve_motion(&self, from: usize, motion: Motion) -> usize {
        match motion {
            Motion::SearchNext { reverse } => self.search_step(from, reverse).unwrap_or(from),
            _ => MotionResolver::from(self)
                .resolve(from, motion)
                .unwrap_or(from),
        }
    }

    pub(super) fn normal_cursor_target(&self, at: usize) -> usize {
        MotionResolver::from(self).normal_cursor_target(at)
    }

    pub(super) fn first_non_blank(&self, from: usize) -> usize {
        MotionResolver::from(self).first_non_blank(from)
    }

    pub(super) fn word_prev(&self, from: usize, big: bool) -> usize {
        MotionResolver::from(self).word_prev(from, big)
    }

    pub fn autoscroll(&self, top: u32, rows: u16) -> Option<u32> {
        if rows == 0 {
            return None;
        }
        let BufferCoords(line, _) = (self.buffer, self.primary().head).into();
        let line = line as u32;
        if line < top {
            Some(line)
        } else if line >= top + rows as u32 {
            Some(line + 1 - rows as u32)
        } else {
            None
        }
    }

    pub fn autoscroll_rows(&self, top: u32, rows: u16, folds: &FoldState) -> Option<u32> {
        if rows == 0 {
            return None;
        }
        let total = LineCount::from(&self.buffer.rope).0 as u32;
        let BufferCoords(line, _) = (self.buffer, self.primary().head).into();
        let row = FoldView::from((folds, total)).buffer_to_row(line as u32);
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
        let BufferCoords(_, current_col) = (&self.buffer, from).into();
        let preferred_col = *self
            .memory()
            .preferred_vertical_col
            .get_or_insert(current_col);
        let BufferCoords(line, _) = (&self.buffer, from).into();
        let target = self.viewport.fold_view.step_rows(line as u32, delta) as usize;
        BufferOffset::from((&self.buffer, BufferCoords(target, preferred_col))).0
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
