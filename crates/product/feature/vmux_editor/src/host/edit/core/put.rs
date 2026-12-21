use super::*;
use crate::edit::register::{RegisterDelete, RegisterLookup};
use crate::host::edit::buffer::{NextGrapheme, TextBufferOps};

impl EditCoreItem<'_, '_> {
    pub(super) fn apply_put(&mut self, before: bool, count: usize, register: Option<char>) -> bool {
        let lookup = RegisterLookup::from((&*self.registers, register));
        let Some(value) = lookup.0.cloned() else {
            return false;
        };
        let was_visual = self.mode.value.is_visual();
        let was_visual_line = self.mode.value == EditMode::VisualLine;
        let (mut visual_insert_at, mut checkpointed) = (None, false);
        if self.mode.value == EditMode::VisualBlock {
            let rows = self.block_rows();
            let start = rows.first().map(|r| r.start);
            self.apply_block_operator(Operator::Delete, &rows, None);
            visual_insert_at = start.map(|pos| pos.min(TextBufferOps(&self.buffer).len_chars()));
            checkpointed = true;
        } else if was_visual {
            let range = self.visual_range();
            let kind = match was_visual_line {
                true => RegisterKind::Linewise,
                false => RegisterKind::Charwise,
            };
            if range.start < range.end {
                let text: String = self.buffer.rope.slice(range.clone()).chars().collect();
                let deleted = RegisterValue { text, kind };
                let _ = RegisterDelete::from((&mut *self.registers, None, deleted));
                self.checkpoint(Group::Other);
                checkpointed = true;
                self.buf_remove(range.clone());
            }
            let pos = range.start.min(self.buffer.rope.len_chars());
            visual_insert_at = Some(pos);
            self.mode.value = EditMode::Normal;
            self.set_caret(pos);
        }
        let text = value.text.repeat(count.max(1));
        if !checkpointed {
            self.checkpoint(Group::Other);
        }
        if self.mode.value == EditMode::Insert && !was_visual {
            let head = self.primary().head;
            self.buf_insert(head, &text);
            self.set_caret(head + text.chars().count());
            return true;
        }
        match value.kind {
            RegisterKind::Charwise => {
                let head = visual_insert_at.unwrap_or(self.primary().head);
                let next = NextGrapheme::from((&*self.buffer, head)).0;
                let at = if before || was_visual {
                    head
                } else {
                    next.min(self.resolve_motion(head, Motion::LineEnd))
                };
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
                        self.buf_insert(self.buffer.rope.len_chars(), "\n");
                    }
                    let ops = TextBufferOps(&self.buffer);
                    let (base, len) = (ops.line_to_char(target), ops.line_len_chars(target));
                    let pad = col.saturating_sub(len);
                    if pad > 0 {
                        self.buf_insert(base + len, &" ".repeat(pad));
                    }
                    self.buf_insert(base + col.min(len + pad), &row.repeat(count.max(1)));
                }
                self.set_caret(TextBufferOps(&self.buffer).coords_to_char(line, col));
            }
            RegisterKind::Linewise => {
                let (line, _) = TextBufferOps(&self.buffer).char_to_coords(self.primary().head);
                let text = match text.ends_with('\n') {
                    true => text,
                    false => format!("{text}\n"),
                };
                let ops = TextBufferOps(&self.buffer);
                let mut at = match (before || was_visual_line, line + 1 < ops.len_lines()) {
                    (true, _) => ops.line_to_char(line),
                    (false, true) => ops.line_to_char(line + 1),
                    (false, false) => ops.len_chars(),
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
