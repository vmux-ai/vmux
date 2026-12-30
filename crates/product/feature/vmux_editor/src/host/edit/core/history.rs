use super::super::document::RevisionChanged;
use super::*;
use crate::edit::undo::{HistoryPush, HistoryRedo, HistoryTimeStep, HistoryUndo, Restored};
use crate::host::editing::document::{RedoApplied, UndoApplied, UndoTimeApplied};

pub(super) struct HistoryRestored;

impl From<(&mut EditCoreItem<'_, '_>, Restored)> for HistoryRestored {
    fn from((core, state): (&mut EditCoreItem<'_, '_>, Restored)) -> Self {
        core.revision.content = uuid::Uuid::new_v4();
        core.buffer.rope = state.rope;
        core.carets.selections = state.selections;
        core.carets.active = 0;
        let slot = CaretMemoryIndex::from(&mut *core.carets).0;
        core.carets.memory[slot].replaced.clear();
        core.revision.current = state.rev;
        core.search.cache = None;
        core.revision.dirty = core.revision.saved != Some(core.revision.current);
        core.transaction.last_group = None;
        let len = CharLen::from(&core.buffer.rope).0;
        for mark in core.navigation.marks.values_mut() {
            *mark = (*mark).min(len);
        }
        Self
    }
}

pub(super) struct CheckpointRecorded;

impl From<(&mut EditCoreItem<'_, '_>, Group)> for CheckpointRecorded {
    fn from((core, group): (&mut EditCoreItem<'_, '_>, Group)) -> Self {
        let wants_snapshot = core.transaction.last_group != Some(group) || group == Group::Other;
        if wants_snapshot && !(core.transaction.in_sweep && core.transaction.sweep_snapshotted) {
            let _ = HistoryPush::from((
                &mut *core.history,
                &core.buffer.rope,
                &core.carets.selections[..],
                core.revision.current,
            ));
            core.transaction.sweep_snapshotted = true;
        }
        core.transaction.last_group = Some(group);
        let _ = RevisionChanged::from(&mut *core.revision);
        let at = PrimarySelection::from(&*core.carets).0.head;
        let _ = super::marks::ChangeRecorded::from((&mut *core.navigation, at));
        Self
    }
}

impl From<&mut EditCoreItem<'_, '_>> for UndoApplied {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let args = (
            &mut *core.history,
            &core.buffer.rope,
            &core.carets.selections[..],
            core.revision.current,
        );
        let Some(state) = HistoryUndo::from(args).0 else {
            return Self(false);
        };
        let _ = HistoryRestored::from((core, state));
        Self(true)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for RedoApplied {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let args = (
            &mut *core.history,
            &core.buffer.rope,
            &core.carets.selections[..],
            core.revision.current,
        );
        let Some(state) = HistoryRedo::from(args).0 else {
            return Self(false);
        };
        let _ = HistoryRestored::from((core, state));
        Self(true)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, bool, usize)> for UndoTimeApplied {
    fn from((core, forward, count): (&mut EditCoreItem<'_, '_>, bool, usize)) -> Self {
        let args = (
            &mut *core.history,
            &core.buffer.rope,
            &core.carets.selections[..],
            core.revision.current,
            forward,
            count,
        );
        let Some(state) = HistoryTimeStep::from(args).0 else {
            return Self(false);
        };
        let _ = HistoryRestored::from((core, state));
        Self(true)
    }
}
