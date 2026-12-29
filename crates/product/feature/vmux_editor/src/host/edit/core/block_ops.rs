use std::ops::Range;

use super::*;
use crate::edit::register::{RegisterDelete, RegisterYank};

impl EditCoreItem<'_, '_> {
    pub(super) fn apply_block_operator(
        &mut self,
        operator: Operator,
        rows: &[Range<usize>],
        register: Option<char>,
    ) -> (bool, Option<RegisterValue>) {
        let text = rows
            .iter()
            .map(|r| RopeSlice::from((&self.buffer.rope, r.clone())).to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let value = RegisterValue {
            text,
            kind: RegisterKind::Blockwise,
        };
        let caret = rows.first().map(|r| r.start).unwrap_or_default();
        match operator {
            Operator::Yank => {
                let _ = RegisterYank::from((&mut *self.registers, register, value.clone()));
                self.mode.value = EditMode::Normal;
                self.set_caret(caret);
                (false, Some(value))
            }
            Operator::Delete | Operator::Change => {
                let _ = RegisterDelete::from((&mut *self.registers, register, value.clone()));
                self.checkpoint(Group::Other);
                for row in rows.iter().rev() {
                    if !row.is_empty() {
                        self.buf_remove(row.clone());
                    }
                }
                let caret_pos = caret.min(CharLen::from(&self.buffer.rope).0);
                if operator == Operator::Change && !rows.is_empty() {
                    let BufferCoords(first_line, col) = (&self.buffer, caret_pos).into();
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
                    let src: String = RopeSlice::from((&self.buffer.rope, row.clone())).to_string();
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
                super::ranges::LineShift::from((self, operator, span)).0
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
