use super::block_ops::BlockOperatorApplied;
use super::history::CheckpointRecorded;
use super::motion::MotionStep;
use super::ranges::BlockRows;
use super::*;
use crate::edit::motion::FirstNonBlank;
use crate::edit::register::{RegisterDelete, RegisterLookup};
use crate::host::editing::document::PutApplied;

#[derive(Clone, Copy)]
struct VisualPutPrepared {
    insert_at: Option<usize>,
    checkpointed: bool,
}

impl From<&mut EditCoreItem<'_, '_>> for VisualPutPrepared {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        if core.mode.value == EditMode::VisualBlock {
            let rows = BlockRows::from((&*core.buffer, &*core.carets)).0;
            let start = rows.first().map(|r| r.start);
            let _ =
                BlockOperatorApplied::from((&mut *core, Operator::Delete, rows.as_slice(), None));
            return Self {
                insert_at: start.map(|pos| pos.min(CharLen::from(&core.buffer.rope).0)),
                checkpointed: true,
            };
        }
        if !matches!(
            core.mode.value,
            EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
        ) {
            return Self {
                insert_at: None,
                checkpointed: false,
            };
        }
        let range = {
            let view = EditCoreReadOnlyItem::from(&*core);
            let primary = PrimarySelection::from(view.carets).0;
            SelectionVisualRange::from((&view, primary)).0
        };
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
            let _ = BufferRemoved::from((&mut *core, range.clone()));
        }
        let pos = range.start.min(CharLen::from(&core.buffer.rope).0);
        core.mode.value = EditMode::Normal;
        let _ = CaretSet::from((&mut *core, pos));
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
            return Self(false);
        };
        let was_visual = matches!(
            core.mode.value,
            EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
        );
        let was_visual_line = core.mode.value == EditMode::VisualLine;
        let prepared = VisualPutPrepared::from(&mut *core);
        let text = value.text.repeat(count.max(1));
        if !prepared.checkpointed {
            let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        }
        if core.mode.value == EditMode::Insert && !was_visual {
            let head = PrimarySelection::from(&*core.carets).0.head;
            let _ = BufferInserted::from((&mut *core, head, text.as_str()));
            let _ = CaretSet::from((&mut *core, head + text.chars().count()));
            return Self(true);
        }
        match value.kind {
            RegisterKind::Charwise => {
                let head = prepared
                    .insert_at
                    .unwrap_or(PrimarySelection::from(&*core.carets).0.head);
                let next = NextGrapheme::from((&*core.buffer, head)).0;
                let at = if before || was_visual {
                    head
                } else {
                    let view = EditCoreReadOnlyItem::from(&*core);
                    next.min(MotionStep::from((&view, head, Motion::LineEnd)).0)
                };
                let _ = BufferInserted::from((&mut *core, at, text.as_str()));
                let _ = CaretSet::from((
                    &mut *core,
                    (at + text.chars().count()).saturating_sub(1).max(at),
                ));
            }
            RegisterKind::Blockwise => {
                let head = prepared
                    .insert_at
                    .unwrap_or(PrimarySelection::from(&*core.carets).0.head);
                let BufferCoords(line, col) = (&*core.buffer, head).into();
                let col = if before || was_visual { col } else { col + 1 };
                for (offset, row) in value.text.split('\n').enumerate() {
                    let target = line + offset;
                    if target >= LineCount::from(&core.buffer.rope).0 {
                        let len = CharLen::from(&core.buffer.rope).0;
                        let _ = BufferInserted::from((&mut *core, len, "\n"));
                    }
                    let base = LineStart::from((&*core.buffer, target)).0;
                    let len = LineLength::from((&*core.buffer, target)).0;
                    let pad = col.saturating_sub(len);
                    if pad > 0 {
                        let _ = BufferInserted::from((
                            &mut *core,
                            base + len,
                            " ".repeat(pad).as_str(),
                        ));
                    }
                    let _ = BufferInserted::from((
                        &mut *core,
                        base + col.min(len + pad),
                        row.repeat(count.max(1)).as_str(),
                    ));
                }
                let target = BufferOffset::from((&*core.buffer, BufferCoords(line, col))).0;
                let _ = CaretSet::from((&mut *core, target));
            }
            RegisterKind::Linewise => {
                let head = PrimarySelection::from(&*core.carets).0.head;
                let BufferCoords(line, _) = (&*core.buffer, head).into();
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
                    let _ = BufferInserted::from((&mut *core, at, "\n"));
                    at += 1;
                }
                let _ = BufferInserted::from((&mut *core, at, text.as_str()));
                let target = FirstNonBlank::from((&*core.buffer, at)).0;
                let _ = CaretSet::from((&mut *core, target));
            }
        }
        Self(true)
    }
}
