use super::block_ops::BlockOperatorApplied;
use super::history::CheckpointRecorded;
use super::*;
use crate::edit::register::{RegisterDelete, RegisterLookup};
use crate::host::editing::document::PutApplied;

struct VisualPutPrepared {
    insert_at: Option<usize>,
    checkpointed: bool,
}

impl From<&mut EditCoreItem<'_, '_>> for VisualPutPrepared {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        if core.mode.value == EditMode::VisualBlock {
            let rows = core.block_rows();
            let start = rows.first().map(|r| r.start);
            let _ =
                BlockOperatorApplied::from((&mut *core, Operator::Delete, rows.as_slice(), None));
            return Self {
                insert_at: start.map(|pos| pos.min(CharLen::from(&core.buffer.rope).0)),
                checkpointed: true,
            };
        }
        if !core.mode.value.is_visual() {
            return Self {
                insert_at: None,
                checkpointed: false,
            };
        }
        let range = core.view().visual_range();
        let kind = if core.mode.value == EditMode::VisualLine {
            RegisterKind::Linewise
        } else {
            RegisterKind::Charwise
        };
        let mut checkpointed = false;
        if range.start < range.end {
            let text = RopeSlice::from((&core.buffer.rope, range.clone())).to_string();
            let _ =
                RegisterDelete::from((&mut *core.registers, None, RegisterValue { text, kind }));
            let _ = CheckpointRecorded::from((&mut *core, Group::Other));
            checkpointed = true;
            core.buf_remove(range.clone());
        }
        let pos = range.start.min(CharLen::from(&core.buffer.rope).0);
        core.mode.value = EditMode::Normal;
        core.set_caret(pos);
        Self {
            insert_at: Some(pos),
            checkpointed,
        }
    }
}

impl From<(&mut EditCoreItem<'_, '_>, bool, usize, Option<char>)> for PutApplied {
    fn from(
        (core, before, count, register): (&mut EditCoreItem<'_, '_>, bool, usize, Option<char>),
    ) -> Self {
        let Some(value) = RegisterLookup::from((&*core.registers, register))
            .0
            .cloned()
        else {
            return Self((false, None));
        };
        let was_visual = core.mode.value.is_visual();
        let was_visual_line = core.mode.value == EditMode::VisualLine;
        let prepared = VisualPutPrepared::from(&mut *core);
        let text = value.text.repeat(count.max(1));
        if !prepared.checkpointed {
            let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        }
        if core.mode.value == EditMode::Insert && !was_visual {
            let head = core.primary().head;
            core.buf_insert(head, &text);
            core.set_caret(head + text.chars().count());
            return Self((true, None));
        }
        match value.kind {
            RegisterKind::Charwise => {
                let head = prepared.insert_at.unwrap_or(core.primary().head);
                let next = NextGrapheme::from((&*core.buffer, head)).0;
                let at = if before || was_visual {
                    head
                } else {
                    next.min(core.resolve_motion(head, Motion::LineEnd))
                };
                core.buf_insert(at, &text);
                core.set_caret((at + text.chars().count()).saturating_sub(1).max(at));
            }
            RegisterKind::Blockwise => {
                let head = prepared.insert_at.unwrap_or(core.primary().head);
                let BufferCoords(line, col) = (&*core.buffer, head).into();
                let col = if before || was_visual { col } else { col + 1 };
                for (offset, row) in value.text.split('\n').enumerate() {
                    let target = line + offset;
                    if target >= LineCount::from(&core.buffer.rope).0 {
                        core.buf_insert(CharLen::from(&core.buffer.rope).0, "\n");
                    }
                    let base = LineStart::from((&*core.buffer, target)).0;
                    let len = LineLength::from((&*core.buffer, target)).0;
                    let pad = col.saturating_sub(len);
                    if pad > 0 {
                        core.buf_insert(base + len, &" ".repeat(pad));
                    }
                    core.buf_insert(base + col.min(len + pad), &row.repeat(count.max(1)));
                }
                core.set_caret(BufferOffset::from((&*core.buffer, BufferCoords(line, col))).0);
            }
            RegisterKind::Linewise => {
                let BufferCoords(line, _) = (&*core.buffer, core.primary().head).into();
                let text = if text.ends_with('\n') {
                    text
                } else {
                    format!("{text}\n")
                };
                let nlines = LineCount::from(&core.buffer.rope).0;
                let len = CharLen::from(&core.buffer.rope).0;
                let mut at = match (before || was_visual_line, line + 1 < nlines) {
                    (true, _) => LineStart::from((&*core.buffer, line)).0,
                    (false, true) => LineStart::from((&*core.buffer, line + 1)).0,
                    (false, false) => len,
                };
                if at == len && at > 0 && CharAt::from((&core.buffer.rope, at - 1)).0 != Some('\n')
                {
                    core.buf_insert(at, "\n");
                    at += 1;
                }
                core.buf_insert(at, &text);
                core.set_caret(core.first_non_blank(at));
            }
        }
        Self((true, None))
    }
}
