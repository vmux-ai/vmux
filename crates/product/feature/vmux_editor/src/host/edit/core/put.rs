use super::*;
use crate::host::edit::buffer::{BufferOps, TextBufferOps};

impl EditCoreItem<'_, '_> {
    pub(super) fn apply_put(&mut self, before: bool, count: usize, register: Option<char>) -> bool {
        let Some(value) = crate::edit::register::RegistersOps(&self.registers)
            .read(register)
            .cloned()
        else {
            return false;
        };
        let was_visual = self.mode.value.is_visual();
        let mut checkpointed = false;
        if self.mode.value == EditMode::VisualBlock {
            let rows = self.block_rows();
            self.apply_block_operator(Operator::Delete, &rows, None);
            checkpointed = true;
        } else if was_visual {
            let range = self.visual_range();
            let kind = if self.mode.value == EditMode::VisualLine {
                RegisterKind::Linewise
            } else {
                RegisterKind::Charwise
            };
            if range.start < range.end {
                let text: String = self.buffer.rope.slice(range.clone()).chars().collect();
                crate::edit::register::RegistersMut(&mut self.registers)
                    .write_delete(None, RegisterValue { text, kind });
                self.checkpoint(Group::Other);
                checkpointed = true;
                self.buf_remove(range.clone());
            }
            self.mode.value = EditMode::Normal;
            self.set_caret(range.start.min(TextBufferOps(&self.buffer).len_chars()));
        }
        let count = count.max(1);
        if !checkpointed {
            self.checkpoint(Group::Other);
        }
        match value.kind {
            RegisterKind::Charwise => {
                let head = self.primary().head;
                let line_end = self.resolve_motion(head, Motion::LineEnd);
                let at = if before || was_visual {
                    head
                } else {
                    BufferOps(&self.buffer).next_grapheme(head).min(line_end)
                };
                let text = value.text.repeat(count);
                self.buf_insert(at, &text);
                let end = at + text.chars().count();
                self.set_caret(end.saturating_sub(1).max(at));
            }
            RegisterKind::Blockwise => {
                let head = self.primary().head;
                let (line, col) = TextBufferOps(&self.buffer).char_to_coords(head);
                let col = if before { col } else { col + 1 };
                for (offset, row) in value.text.split('\n').enumerate() {
                    let target = line + offset;
                    if target >= TextBufferOps(&self.buffer).len_lines() {
                        let end = TextBufferOps(&self.buffer).len_chars();
                        self.buf_insert(end, "\n");
                    }
                    let base = TextBufferOps(&self.buffer).line_to_char(target);
                    let len = TextBufferOps(&self.buffer).line_len_chars(target);
                    let pad = col.saturating_sub(len);
                    if pad > 0 {
                        self.buf_insert(base + len, &" ".repeat(pad));
                    }
                    self.buf_insert(base + col.min(len + pad), &row.repeat(count));
                }
                self.set_caret(TextBufferOps(&self.buffer).coords_to_char(line, col));
            }
            RegisterKind::Linewise => {
                let head = self.primary().head;
                let (line, _) = TextBufferOps(&self.buffer).char_to_coords(head);
                let mut text = value.text.repeat(count);
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                let mut at = if before {
                    TextBufferOps(&self.buffer).line_to_char(line)
                } else if line + 1 < TextBufferOps(&self.buffer).len_lines() {
                    TextBufferOps(&self.buffer).line_to_char(line + 1)
                } else {
                    TextBufferOps(&self.buffer).len_chars()
                };
                if at == TextBufferOps(&self.buffer).len_chars()
                    && at > 0
                    && self.buffer.rope.char(at - 1) != '\n'
                {
                    self.buf_insert(at, "\n");
                    at += 1;
                }
                self.buf_insert(at, &text);
                self.set_caret(self.first_non_blank(at));
            }
        }
        true
    }
}
