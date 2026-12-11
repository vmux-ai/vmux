use super::*;

impl EditCoreItem<'_, '_> {
    pub(super) fn apply_block_operator(
        &mut self,
        operator: Operator,
        rows: &[std::ops::Range<usize>],
        register: Option<char>,
    ) -> (bool, Option<RegisterValue>) {
        let text = rows
            .iter()
            .map(|r| {
                self.buffer
                    .rope
                    .slice(r.clone())
                    .chars()
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        let value = RegisterValue {
            text,
            kind: RegisterKind::Blockwise,
        };
        let caret = rows.first().map(|r| r.start).unwrap_or_default();
        match operator {
            Operator::Yank => {
                crate::edit::register::RegistersMut(&mut self.registers)
                    .write_yank(register, value.clone());
                self.mode.value = EditMode::Normal;
                self.set_caret(caret);
                (false, Some(value))
            }
            Operator::Delete | Operator::Change => {
                crate::edit::register::RegistersMut(&mut self.registers)
                    .write_delete(register, value.clone());
                self.checkpoint(Group::Other);
                for row in rows.iter().rev() {
                    if !row.is_empty() {
                        self.buf_remove(row.clone());
                    }
                }
                let caret_pos =
                    caret.min(crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars());
                if operator == Operator::Change && !rows.is_empty() {
                    let (first_line, col) = crate::host::edit::buffer::TextBufferOps(&self.buffer)
                        .char_to_coords(caret_pos);
                    self.carets.block_insert =
                        Some(((0..rows.len()).map(|i| first_line + i).collect(), col));
                }
                self.mode.value = if operator == Operator::Change {
                    EditMode::Insert
                } else {
                    EditMode::Normal
                };
                self.set_caret(caret_pos);
                (true, Some(value))
            }
            Operator::Upper | Operator::Lower | Operator::ToggleCase => {
                self.checkpoint(Group::Other);
                for row in rows.iter().rev() {
                    if row.is_empty() {
                        continue;
                    }
                    let src: String = self.buffer.rope.slice(row.clone()).chars().collect();
                    let out = Self::transform_case(&src, operator);
                    self.buf_remove(row.clone());
                    self.buf_insert(row.start, &out);
                }
                self.mode.value = EditMode::Normal;
                self.set_caret(caret);
                (true, None)
            }
            Operator::Indent | Operator::Outdent => {
                let span = rows.first().map(|r| r.start).unwrap_or_default()
                    ..rows.last().map(|r| r.end).unwrap_or_default();
                self.mode.value = EditMode::Normal;
                self.apply_line_shift(operator, span)
            }
        }
    }

    pub(crate) fn put(
        &mut self,
        before: bool,
        count: usize,
        register: Option<char>,
    ) -> (bool, Option<RegisterValue>) {
        (self.apply_put(before, count, register), None)
    }
}
