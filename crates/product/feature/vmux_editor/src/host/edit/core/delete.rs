use super::*;

struct DeletedSelection(bool);

impl From<&mut EditCoreItem<'_, '_>> for DeletedSelection {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let sel = core.primary();
        if sel.is_empty() {
            return Self(false);
        }
        core.checkpoint(Group::Other);
        let r = sel.range();
        core.buf_remove(r.clone());
        core.set_caret(r.start);
        Self(true)
    }
}

impl EditCoreItem<'_, '_> {
    pub(crate) fn backspace(&mut self) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        if self.mode.value == EditMode::Replace {
            let head = self.primary().head;
            if let Some(original) = self.memory().replaced.pop()
                && head > 0
            {
                self.checkpoint(Group::Delete);
                self.buf_remove(head - 1..head);
                if let Some(ch) = original {
                    self.buf_insert(head - 1, &ch.to_string());
                }
                self.set_caret(head - 1);
                text_changed = true;
            }
        } else {
            if self.primary().is_empty() {
                let head = self.primary().head;
                if head > 0 {
                    self.checkpoint(Group::Delete);
                    let prev = PrevGrapheme::from((&*self.buffer, head)).0;
                    self.buf_remove(prev..head);
                    self.set_caret(prev);
                    text_changed = true;
                }
            } else {
                text_changed = DeletedSelection::from(self).0;
            }
        }
        (text_changed, None)
    }

    pub(crate) fn delete_forward(&mut self) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        if !self.primary().is_empty() {
            text_changed = DeletedSelection::from(self).0;
        } else {
            let head = self.primary().head;
            if head < CharLen::from(&self.buffer.rope).0 {
                self.checkpoint(Group::Delete);
                let next = NextGrapheme::from((&*self.buffer, head)).0;
                self.buf_remove(head..next);
                text_changed = true;
            }
        }
        (text_changed, None)
    }

    pub(crate) fn delete_word_back(&mut self) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        let head = self.primary().head;
        let target = self.view().word_prev(head, false);
        if target < head {
            self.checkpoint(Group::Delete);
            self.buf_remove(target..head);
            self.set_caret(target);
            text_changed = true;
        }
        (text_changed, None)
    }

    #[cfg(test)]
    pub(super) fn delete_selection(&mut self) -> bool {
        DeletedSelection::from(self).0
    }

    pub(crate) fn replace_char(&mut self, ch: char, count: usize) -> (bool, Option<RegisterValue>) {
        let head = self.primary().head;
        let line_end = self.resolve_motion(head, Motion::LineEnd);
        let mut end = head;
        let mut graphemes = 0usize;
        for _ in 0..count.max(1) {
            let next = NextGrapheme::from((&*self.buffer, end)).0;
            if next == end || next > line_end {
                return (false, None);
            }
            end = next;
            graphemes += 1;
        }
        if graphemes == 0 {
            return (false, None);
        }
        self.checkpoint(Group::Other);
        self.buf_remove(head..end);
        self.buf_insert(head, &ch.to_string().repeat(graphemes));
        self.set_caret(head + graphemes - 1);
        (true, None)
    }
}
