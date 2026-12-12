use super::*;
use crate::edit::register::{RegistersMut, RegistersOps};
use crate::host::edit::buffer::{BufferOps, TextBufferOps};

impl EditCoreItem<'_, '_> {
    pub(super) fn apply_put(&mut self, before: bool, count: usize, register: Option<char>) -> bool {
        let Some(value) = RegistersOps(&self.registers).read(register).cloned() else {
            return false;
        };
        let was_visual = self.mode.value.is_visual();
        let mut visual_insert_at = None;
        let mut checkpointed = false;
        if self.mode.value == EditMode::VisualBlock {
            let rows = self.block_rows();
            let start = rows.first().map(|r| r.start);
            self.apply_block_operator(Operator::Delete, &rows, None);
            visual_insert_at = start.map(|pos| pos.min(TextBufferOps(&self.buffer).len_chars()));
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
                RegistersMut(&mut self.registers).write_delete(None, RegisterValue { text, kind });
                self.checkpoint(Group::Other);
                checkpointed = true;
                self.buf_remove(range.clone());
            }
            let pos = range.start.min(TextBufferOps(&self.buffer).len_chars());
            visual_insert_at = Some(pos);
            self.mode.value = EditMode::Normal;
            self.set_caret(pos);
        }
        let count = count.max(1);
        if !checkpointed {
            self.checkpoint(Group::Other);
        }
        if self.mode.value == EditMode::Insert && !was_visual {
            let (head, text) = (self.primary().head, value.text.repeat(count));
            self.buf_insert(head, &text);
            self.set_caret(head + text.chars().count());
            return true;
        }
        match value.kind {
            RegisterKind::Charwise => {
                let head = visual_insert_at.unwrap_or(self.primary().head);
                let at = if before || was_visual {
                    head
                } else {
                    BufferOps(&self.buffer)
                        .next_grapheme(head)
                        .min(self.resolve_motion(head, Motion::LineEnd))
                };
                let text = value.text.repeat(count);
                self.buf_insert(at, &text);
                self.set_caret((at + text.chars().count()).saturating_sub(1).max(at));
            }
            RegisterKind::Blockwise => {
                let head = visual_insert_at.unwrap_or(self.primary().head);
                let (line, col) = TextBufferOps(&self.buffer).char_to_coords(head);
                let col = if before || was_visual { col } else { col + 1 };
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
                let (line, _) = TextBufferOps(&self.buffer).char_to_coords(self.primary().head);
                let mut text = value.text.repeat(count);
                if !text.ends_with('\n') {
                    text.push('\n');
                }
                let ops = TextBufferOps(&self.buffer);
                let mut at = if before {
                    ops.line_to_char(line)
                } else if line + 1 < ops.len_lines() {
                    ops.line_to_char(line + 1)
                } else {
                    ops.len_chars()
                };
                if at == ops.len_chars() && at > 0 && self.buffer.rope.char(at - 1) != '\n' {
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
