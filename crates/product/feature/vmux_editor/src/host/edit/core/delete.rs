use super::*;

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
                    let prev =
                        crate::host::edit::buffer::BufferOps(&self.buffer).prev_grapheme(head);
                    self.buf_remove(prev..head);
                    self.set_caret(prev);
                    text_changed = true;
                }
            } else {
                text_changed = self.delete_selection();
            }
        }
        (text_changed, None)
    }

    pub(crate) fn delete_forward(&mut self) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        if !self.primary().is_empty() {
            text_changed = self.delete_selection();
        } else {
            let head = self.primary().head;
            if head < crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars() {
                self.checkpoint(Group::Delete);
                let next = crate::host::edit::buffer::BufferOps(&self.buffer).next_grapheme(head);
                self.buf_remove(head..next);
                text_changed = true;
            }
        }
        (text_changed, None)
    }

    pub(crate) fn delete_word_back(&mut self) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        let head = self.primary().head;
        let target = self.word_prev(head, false);
        if target < head {
            self.checkpoint(Group::Delete);
            self.buf_remove(target..head);
            self.set_caret(target);
            text_changed = true;
        }
        (text_changed, None)
    }

    pub(super) fn delete_selection(&mut self) -> bool {
        let sel = self.primary();
        if sel.is_empty() {
            return false;
        }
        self.checkpoint(Group::Other);
        let r = sel.range();
        self.buf_remove(r.clone());
        self.set_caret(r.start);
        true
    }

    pub(crate) fn replace_char(&mut self, ch: char, count: usize) -> (bool, Option<RegisterValue>) {
        let head = self.primary().head;
        let line_end = self.resolve_motion(head, Motion::LineEnd);
        let mut end = head;
        let mut graphemes = 0usize;
        for _ in 0..count.max(1) {
            let next = crate::host::edit::buffer::BufferOps(&self.buffer).next_grapheme(end);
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
