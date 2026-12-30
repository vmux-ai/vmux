use super::history::CheckpointRecorded;
use super::motion::MotionStep;
use super::*;
use crate::edit::motion::WordPrevTarget;
use crate::host::editing::document::{
    BackspaceApplied, CharReplaced, ForwardDeleteApplied, WordBackDeleteApplied,
};

#[derive(Clone, Copy)]
struct DeletedSelection(bool);

impl From<&mut EditCoreItem<'_, '_>> for DeletedSelection {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let sel = PrimarySelection::from(&*core.carets).0;
        if sel.anchor == sel.head {
            return Self(false);
        }
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        let r = Range::from(sel);
        let _ = BufferRemoved::from((&mut *core, r.clone()));
        let _ = CaretSet::from((&mut *core, r.start));
        Self(true)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for BackspaceApplied {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let mut text_changed = false;
        let primary = PrimarySelection::from(&*core.carets).0;
        if core.mode.value == EditMode::Replace {
            let head = primary.head;
            let slot = CaretMemoryIndex::from(&mut *core.carets).0;
            if let Some(original) = core.carets.memory[slot].replaced.pop()
                && head > 0
            {
                let _ = CheckpointRecorded::from((&mut *core, Group::Delete));
                let _ = BufferRemoved::from((&mut *core, head - 1..head));
                if let Some(ch) = original {
                    let _ = BufferInserted::from((&mut *core, head - 1, ch.to_string().as_str()));
                }
                let _ = CaretSet::from((&mut *core, head - 1));
                text_changed = true;
            }
        } else if primary.anchor == primary.head {
            let head = primary.head;
            if head > 0 {
                let _ = CheckpointRecorded::from((&mut *core, Group::Delete));
                let prev = PrevGrapheme::from((&*core.buffer, head)).0;
                let _ = BufferRemoved::from((&mut *core, prev..head));
                let _ = CaretSet::from((&mut *core, prev));
                text_changed = true;
            }
        } else {
            text_changed = DeletedSelection::from(core).0;
        }
        Self(text_changed)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for ForwardDeleteApplied {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let mut text_changed = false;
        let primary = PrimarySelection::from(&*core.carets).0;
        if primary.anchor != primary.head {
            text_changed = DeletedSelection::from(core).0;
        } else {
            let head = primary.head;
            if head < CharLen::from(&core.buffer.rope).0 {
                let _ = CheckpointRecorded::from((&mut *core, Group::Delete));
                let next = NextGrapheme::from((&*core.buffer, head)).0;
                let _ = BufferRemoved::from((&mut *core, head..next));
                text_changed = true;
            }
        }
        Self(text_changed)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for WordBackDeleteApplied {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let mut text_changed = false;
        let head = PrimarySelection::from(&*core.carets).0.head;
        let target = WordPrevTarget::from((&*core.buffer, head, false)).0;
        if target < head {
            let _ = CheckpointRecorded::from((&mut *core, Group::Delete));
            let _ = BufferRemoved::from((&mut *core, target..head));
            let _ = CaretSet::from((&mut *core, target));
            text_changed = true;
        }
        Self(text_changed)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, char, usize)> for CharReplaced {
    fn from((core, ch, count): (&mut EditCoreItem<'_, '_>, char, usize)) -> Self {
        let head = PrimarySelection::from(&*core.carets).0.head;
        let line_end = {
            let view = EditCoreReadOnlyItem::from(&*core);
            MotionStep::from((&view, head, Motion::LineEnd)).0
        };
        let mut end = head;
        let mut graphemes = 0usize;
        for _ in 0..count.max(1) {
            let next = NextGrapheme::from((&*core.buffer, end)).0;
            if next == end || next > line_end {
                return Self(false);
            }
            end = next;
            graphemes += 1;
        }
        if graphemes == 0 {
            return Self(false);
        }
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        let _ = BufferRemoved::from((&mut *core, head..end));
        let _ = BufferInserted::from((&mut *core, head, ch.to_string().repeat(graphemes).as_str()));
        let _ = CaretSet::from((&mut *core, head + graphemes - 1));
        Self(true)
    }
}

#[cfg(test)]
impl EditCoreItem<'_, '_> {
    pub(super) fn delete_selection(&mut self) -> bool {
        DeletedSelection::from(self).0
    }
}
