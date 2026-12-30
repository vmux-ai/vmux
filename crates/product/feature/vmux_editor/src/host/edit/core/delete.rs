use super::history::CheckpointRecorded;
use super::*;
use crate::host::editing::document::{
    BackspaceApplied, CharReplaced, ForwardDeleteApplied, WordBackDeleteApplied,
};

#[derive(Clone, Copy)]
struct DeletedSelection(bool);

impl From<&mut EditCoreItem<'_, '_>> for DeletedSelection {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let sel = core.primary();
        if sel.is_empty() {
            return Self(false);
        }
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        let r = sel.range();
        core.buf_remove(r.clone());
        core.set_caret(r.start);
        Self(true)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for BackspaceApplied {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let mut text_changed = false;
        if core.mode.value == EditMode::Replace {
            let head = core.primary().head;
            if let Some(original) = core.memory().replaced.pop()
                && head > 0
            {
                let _ = CheckpointRecorded::from((&mut *core, Group::Delete));
                core.buf_remove(head - 1..head);
                if let Some(ch) = original {
                    core.buf_insert(head - 1, &ch.to_string());
                }
                core.set_caret(head - 1);
                text_changed = true;
            }
        } else if core.primary().is_empty() {
            let head = core.primary().head;
            if head > 0 {
                let _ = CheckpointRecorded::from((&mut *core, Group::Delete));
                let prev = PrevGrapheme::from((&*core.buffer, head)).0;
                core.buf_remove(prev..head);
                core.set_caret(prev);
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
        if !core.primary().is_empty() {
            text_changed = DeletedSelection::from(core).0;
        } else {
            let head = core.primary().head;
            if head < CharLen::from(&core.buffer.rope).0 {
                let _ = CheckpointRecorded::from((&mut *core, Group::Delete));
                let next = NextGrapheme::from((&*core.buffer, head)).0;
                core.buf_remove(head..next);
                text_changed = true;
            }
        }
        Self(text_changed)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for WordBackDeleteApplied {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let mut text_changed = false;
        let head = core.primary().head;
        let target = core.view().word_prev(head, false);
        if target < head {
            let _ = CheckpointRecorded::from((&mut *core, Group::Delete));
            core.buf_remove(target..head);
            core.set_caret(target);
            text_changed = true;
        }
        Self(text_changed)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, char, usize)> for CharReplaced {
    fn from((core, ch, count): (&mut EditCoreItem<'_, '_>, char, usize)) -> Self {
        let head = core.primary().head;
        let line_end = core.resolve_motion(head, Motion::LineEnd);
        let mut end = head;
        let mut graphemes = 0usize;
        for _ in 0..count.max(1) {
            let next = NextGrapheme::from((&*core.buffer, end)).0;
            if next == end || next > line_end {
                return Self((false, None));
            }
            end = next;
            graphemes += 1;
        }
        if graphemes == 0 {
            return Self((false, None));
        }
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        core.buf_remove(head..end);
        core.buf_insert(head, &ch.to_string().repeat(graphemes));
        core.set_caret(head + graphemes - 1);
        Self((true, None))
    }
}

#[cfg(test)]
impl EditCoreItem<'_, '_> {
    pub(super) fn delete_selection(&mut self) -> bool {
        DeletedSelection::from(self).0
    }
}
