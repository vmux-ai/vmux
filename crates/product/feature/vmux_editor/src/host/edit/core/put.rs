use super::*;
use crate::edit::register::{RegisterDelete, RegisterLookup};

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
            visual_insert_at = start.map(|pos| pos.min(CharLen::from(&self.buffer.rope).0));
            checkpointed = true;
        } else if was_visual {
            let range = self.view().visual_range();
            let kind = if was_visual_line {
                RegisterKind::Linewise
            } else {
                RegisterKind::Charwise
            };
            if range.start < range.end {
                let text = RopeSlice::from((&self.buffer.rope, range.clone())).to_string();
                let deleted = RegisterValue { text, kind };
                let _ = RegisterDelete::from((&mut *self.registers, None, deleted));
                self.checkpoint(Group::Other);
                checkpointed = true;
                self.buf_remove(range.clone());
            }
            let pos = range.start.min(CharLen::from(&self.buffer.rope).0);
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
                let BufferCoords(line, col) = (&*self.buffer, head).into();
                let col = if before || was_visual { col } else { col + 1 };
                for (offset, row) in value.text.split('\n').enumerate() {
                    let target = line + offset;
                    if target >= LineCount::from(&self.buffer.rope).0 {
                        self.buf_insert(CharLen::from(&self.buffer.rope).0, "\n");
                    }
                    let base = LineStart::from((&*self.buffer, target)).0;
                    let len = LineLength::from((&*self.buffer, target)).0;
                    let pad = col.saturating_sub(len);
                    if pad > 0 {
                        self.buf_insert(base + len, &" ".repeat(pad));
                    }
                    self.buf_insert(base + col.min(len + pad), &row.repeat(count.max(1)));
                }
                self.set_caret(BufferOffset::from((&*self.buffer, BufferCoords(line, col))).0);
            }
            RegisterKind::Linewise => {
                let BufferCoords(line, _) = (&*self.buffer, self.primary().head).into();
                let text = if text.ends_with('\n') {
                    text
                } else {
                    format!("{text}\n")
                };
                let nlines = LineCount::from(&self.buffer.rope).0;
                let len = CharLen::from(&self.buffer.rope).0;
                let mut at = match (before || was_visual_line, line + 1 < nlines) {
                    (true, _) => LineStart::from((&*self.buffer, line)).0,
                    (false, true) => LineStart::from((&*self.buffer, line + 1)).0,
                    (false, false) => len,
                };
                if at == len && at > 0 && CharAt::from((&self.buffer.rope, at - 1)).0 != Some('\n')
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
