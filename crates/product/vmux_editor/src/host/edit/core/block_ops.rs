use std::ops::Range;

use super::history::CheckpointRecorded;
use super::ranges::LineShift;
use super::text_edit::TransformedCase;
use super::*;
use crate::edit::register::{RegisterDelete, RegisterYank};

pub(super) struct BlockOperatorApplied(pub(super) (bool, Option<RegisterValue>));

impl
    From<(
        &mut EditCoreItem<'_, '_>,
        Operator,
        &[Range<usize>],
        Option<char>,
    )> for BlockOperatorApplied
{
    fn from(
        (core, operator, rows, register): (
            &mut EditCoreItem<'_, '_>,
            Operator,
            &[Range<usize>],
            Option<char>,
        ),
    ) -> Self {
        let text = rows
            .iter()
            .map(|r| RopeSlice::from((&core.buffer.rope, r.clone())).to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let value = RegisterValue {
            text,
            kind: RegisterKind::Blockwise,
        };
        let caret = rows.first().map(|r| r.start).unwrap_or_default();
        Self(match operator {
            Operator::Yank => {
                let _ = RegisterYank::from((&mut *core.registers, register, value.clone()));
                core.mode.value = EditMode::Normal;
                let _ = CaretSet::from((&mut *core, caret));
                (false, Some(value))
            }
            Operator::Delete | Operator::Change => {
                let _ = RegisterDelete::from((&mut *core.registers, register, value.clone()));
                let _ = CheckpointRecorded::from((&mut *core, Group::Other));
                for row in rows.iter().rev() {
                    if !row.is_empty() {
                        let _ = BufferRemoved::from((&mut *core, row.clone()));
                    }
                }
                let caret_pos = caret.min(CharLen::from(&core.buffer.rope).0);
                if operator == Operator::Change && !rows.is_empty() {
                    let BufferCoords(first_line, col) = (&core.buffer, caret_pos).into();
                    core.carets.block_insert =
                        Some(((0..rows.len()).map(|i| first_line + i).collect(), col));
                }
                core.mode.value = if operator == Operator::Change {
                    EditMode::Insert
                } else {
                    EditMode::Normal
                };
                let _ = CaretSet::from((&mut *core, caret_pos));
                (true, Some(value))
            }
            Operator::Upper | Operator::Lower | Operator::ToggleCase => {
                let _ = CheckpointRecorded::from((&mut *core, Group::Other));
                for row in rows.iter().rev() {
                    if row.is_empty() {
                        continue;
                    }
                    let src: String = RopeSlice::from((&core.buffer.rope, row.clone())).to_string();
                    let out = TransformedCase::from((src.as_str(), operator)).0;
                    let _ = BufferRemoved::from((&mut *core, row.clone()));
                    let _ = BufferInserted::from((&mut *core, row.start, out.as_str()));
                }
                core.mode.value = EditMode::Normal;
                let _ = CaretSet::from((&mut *core, caret));
                (true, None)
            }
            Operator::Indent | Operator::Outdent => {
                let span = rows.first().map(|r| r.start).unwrap_or_default()
                    ..rows.last().map(|r| r.end).unwrap_or_default();
                core.mode.value = EditMode::Normal;
                LineShift::from((core, operator, span)).0
            }
        })
    }
}
