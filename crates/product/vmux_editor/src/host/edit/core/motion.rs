use super::marks::JumpPushed;
use super::search::NextSearchMatch;
use super::*;
use crate::edit::motion::{CharMatch, MotionTarget};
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

pub(super) struct MotionStep(pub(super) usize);

impl From<(&EditCoreReadOnlyItem<'_, '_>, usize, Motion)> for MotionStep {
    fn from((core, from, motion): (&EditCoreReadOnlyItem<'_, '_>, usize, Motion)) -> Self {
        Self(match motion {
            Motion::SearchNext { reverse } => NextSearchMatch::from((core, from, reverse))
                .0
                .unwrap_or(from),
            _ => MotionTarget::from((&MotionResolver::from(core), from, motion))
                .0
                .unwrap_or(from),
        })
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
                    let Some(next) = NextSearchMatch::from((core, at, reverse)).0 else {
                        return Self(None);
                    };
                    at = next;
                }
                Self(Some(at))
            }
            _ => {
                let mut at = from;
                for _ in 0..count {
                    let next = MotionStep::from((core, at, motion)).0;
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
            let slot = CaretMemoryIndex::from(&mut *core.carets).0;
            core.carets.memory[slot].preferred_vertical_col = None;
            let view = EditCoreReadOnlyItem::from(&*core);
            return Self(MotionStep::from((&view, from, motion)).0);
        };
        let BufferCoords(_, current_col) = (&core.buffer, from).into();
        let slot = CaretMemoryIndex::from(&mut *core.carets).0;
        let preferred_col = *core.carets.memory[slot]
            .preferred_vertical_col
            .get_or_insert(current_col);
        let BufferCoords(line, _) = (&core.buffer, from).into();
        let target = SteppedLine::from((&core.viewport.fold_view, line as u32, delta)).0 as usize;
        Self(BufferOffset::from((&core.buffer, BufferCoords(target, preferred_col))).0)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for VerticalForgotten {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let slot = CaretMemoryIndex::from(&mut *core.carets).0;
        core.carets.memory[slot].preferred_vertical_col = None;
        Self
    }
}

impl From<(&mut EditCoreItem<'_, '_>, Motion)> for CaretMoved {
    fn from((core, m): (&mut EditCoreItem<'_, '_>, Motion)) -> Self {
        core.transaction.last_group = None;
        let slot = CaretMemoryIndex::from(&mut *core.carets).0;
        core.carets.memory[slot].replaced.clear();
        if bool::from(m) {
            let _ = JumpPushed::from(&mut *core);
        }
        let selection = PrimarySelection::from(&*core.carets).0;
        let collapse_selection = !matches!(
            core.mode.value,
            EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
        ) && selection.anchor != selection.head;
        let h = if collapse_selection {
            let slot = CaretMemoryIndex::from(&mut *core.carets).0;
            core.carets.memory[slot].preferred_vertical_col = None;
            let range = Range::from(selection);
            match Option::<bool>::from(m) {
                Some(true) => range.start,
                Some(false) => range.end,
                None => {
                    let view = EditCoreReadOnlyItem::from(&*core);
                    MotionStep::from((&view, selection.head, m)).0
                }
            }
        } else {
            NavigationTarget::from((&mut *core, selection.head, m)).0
        };
        if matches!(
            core.mode.value,
            EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
        ) {
            let _ = CaretHeadSet::from((core, h));
        } else {
            let _ = CaretPlaced::from((core, h));
        }
        Self(false)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, Motion)> for CaretSelected {
    fn from((core, m): (&mut EditCoreItem<'_, '_>, Motion)) -> Self {
        core.transaction.last_group = None;
        let head = PrimarySelection::from(&*core.carets).0.head;
        let h = NavigationTarget::from((&mut *core, head, m)).0;
        let _ = CaretHeadSet::from((core, h));
        Self(false)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, EditMode)> for ModeChanged {
    fn from((core, m): (&mut EditCoreItem<'_, '_>, EditMode)) -> Self {
        core.transaction.last_group = None;
        let slot = CaretMemoryIndex::from(&mut *core.carets).0;
        core.carets.memory[slot].replaced.clear();
        core.mode.value = m;
        if m == EditMode::Normal {
            core.carets.block_insert = None;
            let head = PrimarySelection::from(&*core.carets).0.head;
            let _ = CaretSet::from((core, head));
        }
        Self(false)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for SelectionSwapped {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let sel = PrimarySelection::from(&*core.carets).0;
        let _ = ActiveSelectionSet::from((
            &mut *core.carets,
            Selection {
                anchor: sel.head,
                head: sel.anchor,
            },
        ));
        Self(false)
    }
}
