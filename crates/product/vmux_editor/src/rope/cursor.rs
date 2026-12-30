use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::Rope;
use super::ops::{RopeInsert, RopeRemove};
use super::query::{
    ByteLen, ByteToChar, CharAt, CharLen, CharToByte, CharToLine, LineCount, LineToByte, LineToChar,
};

pub struct MultiCursorPlugin;

impl Plugin for MultiCursorPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AddCursorRequest>()
            .add_message::<MoveCursorsRequest>()
            .add_message::<ApplyMultiEditRequest>()
            .add_message::<MultiEditApplied>()
            .add_message::<EditCommitted>()
            .configure_sets(
                Update,
                (
                    MultiCursorSet::Normalize,
                    MultiCursorSet::Add,
                    MultiCursorSet::Move,
                    MultiCursorSet::Edit,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                normalize_selections.in_set(MultiCursorSet::Normalize),
            )
            .add_systems(Update, add_cursors.in_set(MultiCursorSet::Add))
            .add_systems(Update, move_cursors.in_set(MultiCursorSet::Move))
            .add_systems(Update, apply_multi_edits.in_set(MultiCursorSet::Edit));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MultiCursorSet {
    Normalize,
    Add,
    Move,
    Edit,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
#[require(CursorSelection)]
pub struct RopeBuffer {
    pub rope: Rope,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CursorRange {
    pub anchor: usize,
    pub head: usize,
    pub sticky_col: Option<usize>,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CursorSelection {
    pub ranges: Vec<CursorRange>,
    pub primary: usize,
}

impl Default for CursorSelection {
    fn default() -> Self {
        Self {
            ranges: vec![CursorRange::default()],
            primary: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CursorMotion {
    Left,
    Right,
    Up,
    Down,
    LineStart,
    LineEnd,
    DocStart,
    DocEnd,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddCursorRequest {
    pub buffer: Entity,
    pub offset: usize,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveCursorsRequest {
    pub buffer: Entity,
    pub motion: CursorMotion,
    pub extend: bool,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ApplyMultiEditRequest {
    pub buffer: Entity,
    pub insert: String,
    pub delete_backward: usize,
    pub timestamp_ms: u64,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct MultiEditApplied {
    pub buffer: Entity,
    pub edit_count: usize,
    pub char_len: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub(super) struct EditCommitted {
    pub(super) buffer: Entity,
    pub(super) before_rope: Rope,
    pub(super) before_ranges: Vec<CursorRange>,
    pub(super) before_primary: usize,
    pub(super) timestamp_ms: u64,
}

#[derive(Clone, Copy, Debug, Default)]
struct SnapByte(usize);

#[derive(Clone, Copy, Debug, Default)]
struct LineContentEnd(usize);

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct CanonicalSelection;

#[derive(Clone, Copy, Debug, Default)]
struct MovedRange(CursorRange);

#[derive(Clone, Copy, Debug)]
struct EditSpan {
    del_start_char: usize,
    del_end_char: usize,
    del_start_byte: usize,
    del_end_byte: usize,
    is_primary: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct PlannedEditSpans;

#[derive(Clone, Copy, Debug, Default)]
struct AppliedEdits(usize);

fn normalize_selections(
    mut buffers: Query<
        (&RopeBuffer, &mut CursorSelection),
        Or<(Changed<RopeBuffer>, Changed<CursorSelection>)>,
    >,
) {
    for (buffer, mut selection) in &mut buffers {
        let mut normalized = selection.clone();
        let _ = CanonicalSelection::from((&buffer.rope, &mut normalized));
        if normalized != *selection {
            *selection = normalized;
        }
    }
}

fn add_cursors(
    mut requests: MessageReader<AddCursorRequest>,
    mut buffers: Query<(&RopeBuffer, &mut CursorSelection)>,
) {
    for request in requests.read() {
        let Ok((buffer, mut selection)) = buffers.get_mut(request.buffer) else {
            continue;
        };
        let snapped = SnapByte::from((&buffer.rope, request.offset)).0;
        selection.ranges.push(CursorRange {
            anchor: snapped,
            head: snapped,
            sticky_col: None,
        });
        selection.primary = selection.ranges.len().saturating_sub(1);
        let _ = CanonicalSelection::from((&buffer.rope, &mut *selection));
    }
}

fn move_cursors(
    mut requests: MessageReader<MoveCursorsRequest>,
    mut buffers: Query<(&RopeBuffer, &mut CursorSelection)>,
) {
    for request in requests.read() {
        let Ok((buffer, mut selection)) = buffers.get_mut(request.buffer) else {
            continue;
        };
        let _ = CanonicalSelection::from((&buffer.rope, &mut *selection));
        for range in &mut selection.ranges {
            *range = MovedRange::from((&buffer.rope, *range, request.motion, request.extend)).0;
        }
        let _ = CanonicalSelection::from((&buffer.rope, &mut *selection));
    }
}

fn apply_multi_edits(
    mut requests: MessageReader<ApplyMultiEditRequest>,
    mut buffers: Query<(&mut RopeBuffer, &mut CursorSelection)>,
    mut applied: MessageWriter<MultiEditApplied>,
    mut committed: MessageWriter<EditCommitted>,
) {
    for request in requests.read() {
        if request.insert.is_empty() && request.delete_backward == 0 {
            continue;
        }
        let Ok((mut buffer, mut selection)) = buffers.get_mut(request.buffer) else {
            continue;
        };
        let _ = CanonicalSelection::from((&buffer.rope, &mut *selection));
        let mut spans = Vec::with_capacity(selection.ranges.len());
        let _ = PlannedEditSpans::from((
            &buffer.rope,
            &*selection,
            request.insert.as_str(),
            request.delete_backward,
            &mut spans,
        ));
        let has_mutation = !request.insert.is_empty()
            || spans
                .iter()
                .any(|span| span.del_start_char < span.del_end_char);
        if !has_mutation {
            continue;
        }
        let before_rope = buffer.rope.clone();
        let before_ranges = selection.ranges.clone();
        let before_primary = selection.primary;
        let edit_count = AppliedEdits::from((
            &mut buffer.rope,
            &mut *selection,
            spans.as_slice(),
            request.insert.as_str(),
        ))
        .0;
        let _ = CanonicalSelection::from((&buffer.rope, &mut *selection));
        committed.write(EditCommitted {
            buffer: request.buffer,
            before_rope,
            before_ranges,
            before_primary,
            timestamp_ms: request.timestamp_ms,
        });
        applied.write(MultiEditApplied {
            buffer: request.buffer,
            edit_count,
            char_len: CharLen::from(&buffer.rope).0,
        });
    }
}

impl From<(&Rope, usize)> for SnapByte {
    fn from((rope, offset): (&Rope, usize)) -> Self {
        let clamped = offset.min(ByteLen::from(rope).0);
        let ch = ByteToChar::from((rope, clamped)).0;
        Self(CharToByte::from((rope, ch)).0)
    }
}

impl From<(&Rope, usize)> for LineContentEnd {
    fn from((rope, line_idx): (&Rope, usize)) -> Self {
        let total_lines = LineCount::from(rope).0;
        if line_idx + 1 >= total_lines {
            return Self(CharLen::from(rope).0);
        }
        let next_start = LineToChar::from((rope, line_idx + 1)).0;
        if next_start == 0 {
            return Self(0);
        }
        match CharAt::from((rope, next_start - 1)).0 {
            Some('\n') => {
                if next_start >= 2 && CharAt::from((rope, next_start - 2)).0 == Some('\r') {
                    Self(next_start - 2)
                } else {
                    Self(next_start - 1)
                }
            }
            Some('\r') => Self(next_start - 1),
            _ => Self(next_start),
        }
    }
}

impl From<(&Rope, &mut CursorSelection)> for CanonicalSelection {
    fn from((rope, selection): (&Rope, &mut CursorSelection)) -> Self {
        if selection.ranges.is_empty() {
            selection.ranges.push(CursorRange::default());
            selection.primary = 0;
            return Self;
        }
        let primary_idx = selection
            .primary
            .min(selection.ranges.len().saturating_sub(1));
        let mut tagged: Vec<(CursorRange, bool)> = Vec::with_capacity(selection.ranges.len());
        for (idx, range) in selection.ranges.iter().enumerate() {
            let anchor = SnapByte::from((rope, range.anchor)).0;
            let head = SnapByte::from((rope, range.head)).0;
            tagged.push((
                CursorRange {
                    anchor,
                    head,
                    sticky_col: range.sticky_col,
                },
                idx == primary_idx,
            ));
        }
        tagged
            .sort_by_key(|(range, _)| (range.anchor.min(range.head), range.anchor.max(range.head)));
        let mut merged: Vec<(CursorRange, bool)> = Vec::with_capacity(tagged.len());
        for (curr, curr_primary) in tagged {
            let c_start = curr.anchor.min(curr.head);
            let c_end = curr.anchor.max(curr.head);
            let Some((prev, prev_primary)) = merged.last_mut() else {
                merged.push((curr, curr_primary));
                continue;
            };
            let p_start = prev.anchor.min(prev.head);
            let p_end = prev.anchor.max(prev.head);
            let overlaps =
                c_start < p_end || (c_start == p_end && (p_start == p_end || c_start == c_end));
            if overlaps {
                let start = p_start.min(c_start);
                let end = p_end.max(c_end);
                let forward = if curr_primary {
                    curr.head >= curr.anchor
                } else {
                    prev.head >= prev.anchor
                };
                let (anchor, head) = if forward { (start, end) } else { (end, start) };
                let sticky_col = if curr_primary {
                    curr.sticky_col
                } else {
                    prev.sticky_col
                };
                *prev = CursorRange {
                    anchor,
                    head,
                    sticky_col,
                };
                *prev_primary = *prev_primary || curr_primary;
            } else {
                merged.push((curr, curr_primary));
            }
        }
        selection.ranges.clear();
        selection.primary = 0;
        for (idx, (range, is_primary)) in merged.into_iter().enumerate() {
            if is_primary {
                selection.primary = idx;
            }
            selection.ranges.push(range);
        }
        Self
    }
}

impl From<(&Rope, CursorRange, CursorMotion, bool)> for MovedRange {
    fn from((rope, range, motion, extend): (&Rope, CursorRange, CursorMotion, bool)) -> Self {
        let head_char = ByteToChar::from((rope, range.head)).0;
        let (head, sticky_col) = match motion {
            CursorMotion::Left if !extend && range.anchor != range.head => {
                (range.anchor.min(range.head), None)
            }
            CursorMotion::Left => (
                CharToByte::from((rope, head_char.saturating_sub(1))).0,
                None,
            ),
            CursorMotion::Right if !extend && range.anchor != range.head => {
                (range.anchor.max(range.head), None)
            }
            CursorMotion::Right => {
                let total = CharLen::from(rope).0;
                (CharToByte::from((rope, (head_char + 1).min(total))).0, None)
            }
            CursorMotion::Up | CursorMotion::Down => {
                let line = CharToLine::from((rope, head_char)).0;
                let line_start = LineToChar::from((rope, line)).0;
                let desired = range
                    .sticky_col
                    .unwrap_or(head_char.saturating_sub(line_start));
                let last_line = LineCount::from(rope).0.saturating_sub(1);
                let target_line = if motion == CursorMotion::Up {
                    line.saturating_sub(1)
                } else {
                    (line + 1).min(last_line)
                };
                let target_start = LineToChar::from((rope, target_line)).0;
                let target_end = LineContentEnd::from((rope, target_line)).0;
                let col = desired.min(target_end.saturating_sub(target_start));
                (
                    CharToByte::from((rope, target_start + col)).0,
                    Some(desired),
                )
            }
            CursorMotion::LineStart => {
                let line = CharToLine::from((rope, head_char)).0;
                (LineToByte::from((rope, line)).0, None)
            }
            CursorMotion::LineEnd => {
                let line = CharToLine::from((rope, head_char)).0;
                let end_char = LineContentEnd::from((rope, line)).0;
                (CharToByte::from((rope, end_char)).0, None)
            }
            CursorMotion::DocStart => (0, None),
            CursorMotion::DocEnd => (ByteLen::from(rope).0, None),
        };
        Self(CursorRange {
            anchor: if extend { range.anchor } else { head },
            head,
            sticky_col,
        })
    }
}

impl From<(&Rope, &CursorSelection, &str, usize, &mut Vec<EditSpan>)> for PlannedEditSpans {
    fn from(
        (rope, selection, insert, delete_backward, out): (
            &Rope,
            &CursorSelection,
            &str,
            usize,
            &mut Vec<EditSpan>,
        ),
    ) -> Self {
        out.clear();
        for (idx, range) in selection.ranges.iter().enumerate() {
            let start_byte = range.anchor.min(range.head);
            let end_byte = range.anchor.max(range.head);
            let start_char = ByteToChar::from((rope, start_byte)).0;
            let end_char = ByteToChar::from((rope, end_byte)).0;
            let del_start_char = if start_char < end_char {
                if insert.is_empty() && delete_backward > 1 {
                    start_char.saturating_sub(delete_backward - 1)
                } else {
                    start_char
                }
            } else {
                start_char.saturating_sub(delete_backward)
            };
            let del_start_byte = CharToByte::from((rope, del_start_char)).0;
            let span = EditSpan {
                del_start_char,
                del_end_char: end_char,
                del_start_byte,
                del_end_byte: end_byte,
                is_primary: idx == selection.primary,
            };
            match out.last_mut() {
                Some(prev)
                    if span.del_start_char < prev.del_end_char
                        || (span.del_start_char == prev.del_end_char
                            && (prev.del_start_char == prev.del_end_char
                                || span.del_start_char == span.del_end_char)) =>
                {
                    prev.del_start_char = prev.del_start_char.min(span.del_start_char);
                    prev.del_end_char = prev.del_end_char.max(span.del_end_char);
                    prev.del_start_byte = prev.del_start_byte.min(span.del_start_byte);
                    prev.del_end_byte = prev.del_end_byte.max(span.del_end_byte);
                    prev.is_primary = prev.is_primary || span.is_primary;
                }
                _ => out.push(span),
            }
        }
        Self
    }
}

impl From<(&mut Rope, &mut CursorSelection, &[EditSpan], &str)> for AppliedEdits {
    fn from(
        (rope, selection, spans, insert): (&mut Rope, &mut CursorSelection, &[EditSpan], &str),
    ) -> Self {
        let mut applied_count = 0usize;
        for span in spans.iter().rev() {
            let mut mutated = false;
            if span.del_start_char < span.del_end_char {
                let _ = RopeRemove::from((&mut *rope, span.del_start_char..span.del_end_char));
                mutated = true;
            }
            if !insert.is_empty() {
                let _ = RopeInsert::from((&mut *rope, span.del_start_char, insert));
                mutated = true;
            }
            if mutated {
                applied_count += 1;
            }
        }
        let inserted_bytes = insert.len() as isize;
        let mut delta = 0isize;
        selection.ranges.clear();
        selection.primary = 0;
        for (idx, span) in spans.iter().enumerate() {
            let removed_bytes = (span.del_end_byte - span.del_start_byte) as isize;
            let new_pos = (span.del_start_byte as isize + delta + inserted_bytes).max(0) as usize;
            delta += inserted_bytes - removed_bytes;
            if span.is_primary {
                selection.primary = idx;
            }
            selection.ranges.push(CursorRange {
                anchor: new_pos,
                head: new_pos,
                sticky_col: None,
            });
        }
        Self(applied_count)
    }
}
