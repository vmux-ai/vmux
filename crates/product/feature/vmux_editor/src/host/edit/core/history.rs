use super::*;

impl EditCoreItem<'_, '_> {
    pub(crate) fn undo(&mut self) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        if let Some(state) = crate::edit::undo::HistoryMut(&mut self.history).undo(
            &self.buffer.rope,
            &self.carets.selections,
            self.revision.current,
        ) {
            self.restore(state);
            text_changed = true;
        }
        (text_changed, None)
    }

    pub(crate) fn redo(&mut self) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        if let Some(state) = crate::edit::undo::HistoryMut(&mut self.history).redo(
            &self.buffer.rope,
            &self.carets.selections,
            self.revision.current,
        ) {
            self.restore(state);
            text_changed = true;
        }
        (text_changed, None)
    }

    pub(crate) fn undo_time(
        &mut self,
        forward: bool,
        count: usize,
    ) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        if let Some(state) = crate::edit::undo::HistoryMut(&mut self.history).step_time(
            &self.buffer.rope,
            &self.carets.selections,
            self.revision.current,
            forward,
            count,
        ) {
            self.restore(state);
            text_changed = true;
        }
        (text_changed, None)
    }

    pub(super) fn snapshot(&mut self) {
        crate::edit::undo::HistoryMut(&mut self.history).push(
            &self.buffer.rope,
            &self.carets.selections,
            self.revision.current,
        );
    }

    pub(super) fn restore(&mut self, state: crate::edit::undo::Restored) {
        self.revision.content = uuid::Uuid::new_v4();
        self.buffer.rope = state.rope;
        self.carets.selections = state.selections;
        self.carets.active = 0;
        self.memory().replaced.clear();
        self.revision.current = state.rev;
        self.search.cache = None;
        self.revision.dirty = self.revision.saved != Some(self.revision.current);
        self.break_group();
        let len = crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars();
        for mark in self.navigation.marks.values_mut() {
            *mark = (*mark).min(len);
        }
    }

    pub(super) fn checkpoint(&mut self, group: Group) {
        let wants_snapshot = self.transaction.last_group != Some(group) || group == Group::Other;
        if wants_snapshot && !(self.transaction.in_sweep && self.transaction.sweep_snapshotted) {
            self.snapshot();
            self.transaction.sweep_snapshotted = true;
        }
        self.transaction.last_group = Some(group);
        super::super::document::RevisionMut(&mut self.revision).change();
        let at = self.primary().head;
        if self.navigation.changes.last() != Some(&at) {
            self.navigation.changes.push(at);
        }
        self.navigation.change_index = self.navigation.changes.len().saturating_sub(1);
    }
}
