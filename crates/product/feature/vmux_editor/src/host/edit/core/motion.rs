use super::marks::JumpPushed;
use super::*;
use crate::edit::motion::{
    CharMatch, FirstNonBlank, MotionTarget, NormalCursorTarget, WordPrevTarget,
};
use crate::fold::SteppedLine;
use crate::host::editing::document::{
    CaretMoved, CaretSelected, ModeChanged, SelectionSwapped, VerticalForgotten,
};

impl<'w> From<&EditCoreReadOnlyItem<'w, '_>> for MotionResolver<'w> {
    fn from(core: &EditCoreReadOnlyItem<'w, '_>) -> Self {
        Self {
            buffer: core.buffer,
            fold_view: &core.viewport.fold_view,
            rows: core.viewport.rows,
            top_row: core.viewport.top_row,
        }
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
                Self(CharMatch::from((core.buffer, from, ch, forward, till, count)).0)
            }
            Motion::MatchPair => {
                Self(MotionTarget::from((&MotionResolver::from(core), from, motion)).0)
            }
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
            _ => MotionTarget::from((&MotionResolver::from(self), from, motion))
                .0
                .unwrap_or(from),
        }
    }

    pub(super) fn normal_cursor_target(&self, at: usize) -> usize {
        NormalCursorTarget::from((self.buffer, at)).0
    }

    pub(super) fn first_non_blank(&self, from: usize) -> usize {
        FirstNonBlank::from((self.buffer, from)).0
    }

    pub(super) fn word_prev(&self, from: usize, big: bool) -> usize {
        WordPrevTarget::from((self.buffer, from, big)).0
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
}

pub(super) struct NavigationTarget(pub(super) usize);

impl From<(&mut EditCoreItem<'_, '_>, usize, Motion)> for NavigationTarget {
    fn from((core, from, motion): (&mut EditCoreItem<'_, '_>, usize, Motion)) -> Self {
        let delta = match motion {
            Motion::Up => Some(-1),
            Motion::Down => Some(1),
            Motion::PageUp => Some(-(core.viewport.rows.max(1) as i64)),
            Motion::PageDown => Some(core.viewport.rows.max(1) as i64),
            _ => None,
        };
        let Some(delta) = delta else {
            core.memory().preferred_vertical_col = None;
            return Self(core.resolve_motion(from, motion));
        };
        let BufferCoords(_, current_col) = (&core.buffer, from).into();
        let preferred_col = *core
            .memory()
            .preferred_vertical_col
            .get_or_insert(current_col);
        let BufferCoords(line, _) = (&core.buffer, from).into();
        let target = SteppedLine::from((&core.viewport.fold_view, line as u32, delta)).0 as usize;
        Self(BufferOffset::from((&core.buffer, BufferCoords(target, preferred_col))).0)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for VerticalForgotten {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        core.memory().preferred_vertical_col = None;
        Self
    }
}

impl From<(&mut EditCoreItem<'_, '_>, Motion)> for CaretMoved {
    fn from((core, m): (&mut EditCoreItem<'_, '_>, Motion)) -> Self {
        core.break_group();
        core.memory().replaced.clear();
        if bool::from(m) {
            let _ = JumpPushed::from(&mut *core);
        }
        let selection = core.primary();
        let collapse_selection = !core.mode.value.is_visual() && !selection.is_empty();
        let h = if collapse_selection {
            core.memory().preferred_vertical_col = None;
            match Option::<bool>::from(m) {
                Some(true) => selection.range().start,
                Some(false) => selection.range().end,
                None => core.resolve_motion(selection.head, m),
            }
        } else {
            NavigationTarget::from((&mut *core, selection.head, m)).0
        };
        if core.mode.value.is_visual() {
            core.set_head(h);
        } else {
            core.place_caret(h);
        }
        Self((false, None))
    }
}

impl From<(&mut EditCoreItem<'_, '_>, Motion)> for CaretSelected {
    fn from((core, m): (&mut EditCoreItem<'_, '_>, Motion)) -> Self {
        core.break_group();
        let head = core.primary().head;
        let h = NavigationTarget::from((&mut *core, head, m)).0;
        core.set_head(h);
        Self(false)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, EditMode)> for ModeChanged {
    fn from((core, m): (&mut EditCoreItem<'_, '_>, EditMode)) -> Self {
        core.break_group();
        core.memory().replaced.clear();
        core.mode.value = m;
        if m == EditMode::Normal {
            core.carets.block_insert = None;
            core.set_caret(core.primary().head);
        }
        Self(false)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for SelectionSwapped {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let sel = core.primary();
        core.set_active(Selection {
            anchor: sel.head,
            head: sel.anchor,
        });
        Self(false)
    }
}
