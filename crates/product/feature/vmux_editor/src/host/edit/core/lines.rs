use super::history::CheckpointRecorded;
use super::ranges::LineIndent;
use super::*;
use crate::host::editing::document::{LineOpened, LinesJoined};

impl From<(&mut EditCoreItem<'_, '_>, usize, bool)> for LinesJoined {
    fn from((core, count, spaces): (&mut EditCoreItem<'_, '_>, usize, bool)) -> Self {
        let mut text_changed = false;
        for _ in 0..count.max(2) - 1 {
            let head = PrimarySelection::from(&*core.carets).0.head;
            let BufferCoords(line, _) = (&core.buffer, head).into();
            if line + 1 >= LineCount::from(&core.buffer.rope).0 {
                break;
            }
            let start = LineStart::from((&core.buffer, line)).0;
            let end = start + LineLength::from((&core.buffer, line)).0;
            let next = LineStart::from((&core.buffer, line + 1)).0;
            let next_len = LineLength::from((&core.buffer, line + 1)).0;
            let mut skip = 0;
            while skip < next_len {
                let c = CharAt::from((&core.buffer.rope, next + skip)).0;
                if matches!(c, Some(' ' | '\t')) {
                    skip += 1;
                } else {
                    break;
                }
            }
            if !text_changed {
                let _ = CheckpointRecorded::from((&mut *core, Group::Other));
            }
            let _ = BufferRemoved::from((&mut *core, end..next + skip));
            if spaces
                && end > start
                && end < CharLen::from(&core.buffer.rope).0
                && !matches!(CharAt::from((&core.buffer.rope, end)).0, Some('\n' | ')'))
                && CharAt::from((&core.buffer.rope, end - 1)).0 != Some(' ')
            {
                let _ = BufferInserted::from((&mut *core, end, " "));
            }
            let _ = CaretSet::from((&mut *core, end));
            text_changed = true;
        }
        Self(text_changed)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, bool)> for LineOpened {
    fn from((core, above): (&mut EditCoreItem<'_, '_>, bool)) -> Self {
        let head = PrimarySelection::from(&*core.carets).0.head;
        let BufferCoords(line, _) = (&core.buffer, head).into();
        let indent = LineIndent::from((&*core.buffer, line)).0;
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        core.mode.value = EditMode::Insert;
        if above {
            let at = LineStart::from((&core.buffer, line)).0;
            let _ = BufferInserted::from((&mut *core, at, format!("{indent}\n").as_str()));
            let _ = CaretSet::from((&mut *core, at + indent.chars().count()));
        } else {
            let at =
                LineStart::from((&core.buffer, line)).0 + LineLength::from((&core.buffer, line)).0;
            let _ = BufferInserted::from((&mut *core, at, format!("\n{indent}").as_str()));
            let _ = CaretSet::from((&mut *core, at + 1 + indent.chars().count()));
        }
        Self(true)
    }
}
