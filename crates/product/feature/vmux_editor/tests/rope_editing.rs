#![cfg(any(feature = "tool", feature = "host"))]

use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;

use vmux_editor::rope::{
    AddCursorRequest, ApplyMultiEditRequest, BeginTransactionRequest, CursorMotion, CursorRange,
    CursorSelection, HistoryChanged, HistoryConfig, HistorySnapshot, HistoryStack,
    MoveCursorsRequest, MultiCursorPlugin, MultiEditApplied, RedoRequest, Rope, RopeBuffer,
    UndoHistoryPlugin, UndoRequest,
};

fn editor_app() -> App {
    let mut app = App::new();
    app.add_plugins((MultiCursorPlugin, UndoHistoryPlugin));
    app
}

fn drain_edits(app: &mut App) -> Vec<MultiEditApplied> {
    app.world_mut()
        .resource_mut::<Messages<MultiEditApplied>>()
        .drain()
        .collect()
}

fn drain_history(app: &mut App) -> Vec<HistoryChanged> {
    app.world_mut()
        .resource_mut::<Messages<HistoryChanged>>()
        .drain()
        .collect()
}

fn buffer_text(app: &App, entity: Entity) -> String {
    app.world()
        .get::<RopeBuffer>(entity)
        .expect("RopeBuffer")
        .rope
        .to_string()
}

fn buffer_selection(app: &App, entity: Entity) -> CursorSelection {
    app.world()
        .get::<CursorSelection>(entity)
        .expect("CursorSelection")
        .clone()
}

fn buffer_history(app: &App, entity: Entity) -> HistoryStack {
    app.world()
        .get::<HistoryStack>(entity)
        .expect("HistoryStack")
        .clone()
}

fn caret(pos: usize) -> CursorRange {
    CursorRange {
        anchor: pos,
        head: pos,
        sticky_col: None,
    }
}

fn sticky_caret(pos: usize, col: usize) -> CursorRange {
    CursorRange {
        anchor: pos,
        head: pos,
        sticky_col: Some(col),
    }
}

fn send_move(app: &mut App, buffer: Entity, motion: CursorMotion, extend: bool) {
    app.world_mut().write_message(MoveCursorsRequest {
        buffer,
        motion,
        extend,
    });
    app.update();
}

fn send_edit(
    app: &mut App,
    buffer: Entity,
    insert: &str,
    delete_backward: usize,
    timestamp_ms: u64,
) {
    app.world_mut().write_message(ApplyMultiEditRequest {
        buffer,
        insert: insert.to_owned(),
        delete_backward,
        timestamp_ms,
    });
    app.update();
}

#[test]
fn multicursor_simultaneous_insert_and_backspace_with_overlap_merge_and_utf8() {
    let mut app = editor_app();
    let initial = "héllo 🌍 world café";
    let world_byte = initial.find("world").expect("world");
    let cafe_byte = initial.find("café").expect("café");
    let buffer = app
        .world_mut()
        .spawn((
            RopeBuffer {
                rope: Rope::from(initial),
            },
            CursorSelection {
                ranges: vec![caret(cafe_byte), caret(2), caret(world_byte)],
                primary: 0,
            },
        ))
        .id();

    app.update();
    let sel = buffer_selection(&app, buffer);
    assert_eq!(sel.ranges.len(), 3);
    assert_eq!(sel.ranges[0].head, 1);
    assert_eq!(sel.ranges[1].head, world_byte);
    assert_eq!(sel.ranges[2].head, cafe_byte);
    assert_eq!(sel.primary, 2);

    send_edit(&mut app, buffer, "★", 0, 100);
    let expected_after_insert = "h★éllo 🌍 ★world ★café";
    assert_eq!(buffer_text(&app, buffer), expected_after_insert);
    assert_eq!(
        drain_edits(&mut app),
        vec![MultiEditApplied {
            buffer,
            edit_count: 3,
            char_len: expected_after_insert.chars().count(),
        }]
    );
    let sel = buffer_selection(&app, buffer);
    let star_len = "★".len();
    assert_eq!(
        sel.ranges
            .iter()
            .map(|r| (r.anchor, r.head))
            .collect::<Vec<_>>(),
        vec![
            (1 + star_len, 1 + star_len),
            (world_byte + 2 * star_len, world_byte + 2 * star_len),
            (cafe_byte + 3 * star_len, cafe_byte + 3 * star_len),
        ]
    );

    send_edit(&mut app, buffer, "", 1, 200);
    assert_eq!(buffer_text(&app, buffer), initial);

    let globe_end = initial.find("🌍").expect("globe") + "🌍".len();
    app.world_mut().write_message(AddCursorRequest {
        buffer,
        offset: globe_end,
    });
    app.world_mut().write_message(AddCursorRequest {
        buffer,
        offset: globe_end - 1,
    });
    app.update();
    assert_eq!(buffer_selection(&app, buffer).ranges.len(), 5);

    let overlap_buf = app
        .world_mut()
        .spawn((
            RopeBuffer {
                rope: Rope::from("a🦀b🦀c"),
            },
            CursorSelection {
                ranges: vec![
                    CursorRange {
                        anchor: 1,
                        head: 6,
                        sticky_col: None,
                    },
                    CursorRange {
                        anchor: 5,
                        head: 10,
                        sticky_col: None,
                    },
                ],
                primary: 1,
            },
        ))
        .id();
    app.update();
    let merged = buffer_selection(&app, overlap_buf);
    assert_eq!(
        merged.ranges,
        vec![CursorRange {
            anchor: 1,
            head: 10,
            sticky_col: None
        }]
    );
    assert_eq!(merged.primary, 0);

    send_edit(&mut app, overlap_buf, "!", 0, 300);
    assert_eq!(buffer_text(&app, overlap_buf), "a!c");

    let converge_buf = app
        .world_mut()
        .spawn((
            RopeBuffer {
                rope: Rope::from("abcd"),
            },
            CursorSelection {
                ranges: vec![caret(2), caret(3)],
                primary: 0,
            },
        ))
        .id();
    send_edit(&mut app, converge_buf, "", 2, 400);
    assert_eq!(buffer_text(&app, converge_buf), "d");
    assert_eq!(buffer_selection(&app, converge_buf).ranges, vec![caret(0)]);
}

#[test]
fn sticky_column_vertical_cursor_movement_across_short_long_and_utf8_lines() {
    let mut app = editor_app();
    let text = "0123456789\nab\n\n🦀é0123456\r\nend";
    let buffer = app
        .world_mut()
        .spawn((
            RopeBuffer {
                rope: Rope::from(text),
            },
            CursorSelection {
                ranges: vec![caret(7)],
                primary: 0,
            },
        ))
        .id();

    send_move(&mut app, buffer, CursorMotion::Down, false);
    let line1_end = "0123456789\nab".len();
    assert_eq!(
        buffer_selection(&app, buffer).ranges,
        vec![sticky_caret(line1_end, 7)]
    );

    send_move(&mut app, buffer, CursorMotion::Down, false);
    let line2_start = "0123456789\nab\n".len();
    assert_eq!(
        buffer_selection(&app, buffer).ranges,
        vec![sticky_caret(line2_start, 7)]
    );

    send_move(&mut app, buffer, CursorMotion::Down, false);
    let line3_col7 = "0123456789\nab\n\n🦀é01234".len();
    assert_eq!(
        buffer_selection(&app, buffer).ranges,
        vec![sticky_caret(line3_col7, 7)]
    );

    send_move(&mut app, buffer, CursorMotion::Down, false);
    assert_eq!(
        buffer_selection(&app, buffer).ranges,
        vec![sticky_caret(text.len(), 7)]
    );

    for _ in 0..4 {
        send_move(&mut app, buffer, CursorMotion::Up, false);
    }
    assert_eq!(
        buffer_selection(&app, buffer).ranges,
        vec![sticky_caret(7, 7)]
    );

    send_move(&mut app, buffer, CursorMotion::Right, true);
    assert_eq!(
        buffer_selection(&app, buffer).ranges,
        vec![CursorRange {
            anchor: 7,
            head: 8,
            sticky_col: None
        }]
    );

    send_move(&mut app, buffer, CursorMotion::LineEnd, false);
    assert_eq!(buffer_selection(&app, buffer).ranges[0].head, 10);
    send_move(&mut app, buffer, CursorMotion::LineStart, false);
    assert_eq!(buffer_selection(&app, buffer).ranges[0].head, 0);
    send_move(&mut app, buffer, CursorMotion::DocEnd, false);
    assert_eq!(buffer_selection(&app, buffer).ranges[0].head, text.len());
    send_move(&mut app, buffer, CursorMotion::DocStart, false);
    assert_eq!(buffer_selection(&app, buffer).ranges[0].head, 0);
}

#[test]
fn grouped_coalesced_undo_redo_transaction_boundary_truncation_and_depth_cap() {
    let mut app = editor_app();
    let buffer = app
        .world_mut()
        .spawn((
            RopeBuffer {
                rope: Rope::from(""),
            },
            HistoryConfig {
                max_entries: 3,
                coalesce_window_ms: 500,
            },
        ))
        .id();

    send_edit(&mut app, buffer, "a", 0, 100);
    send_edit(&mut app, buffer, "b", 0, 350);
    send_edit(&mut app, buffer, "c", 0, 600);
    assert_eq!(buffer_text(&app, buffer), "abc");
    assert_eq!(buffer_history(&app, buffer).undo.len(), 1);
    assert_eq!(buffer_history(&app, buffer).redo.len(), 0);

    app.world_mut()
        .write_message(BeginTransactionRequest { buffer });
    send_edit(&mut app, buffer, "!", 0, 650);
    assert_eq!(buffer_text(&app, buffer), "abc!");
    assert_eq!(buffer_history(&app, buffer).undo.len(), 2);

    send_edit(&mut app, buffer, "?", 0, 1500);
    assert_eq!(buffer_text(&app, buffer), "abc!?");
    assert_eq!(buffer_history(&app, buffer).undo.len(), 3);

    send_edit(&mut app, buffer, "Z", 0, 2500);
    assert_eq!(buffer_text(&app, buffer), "abc!?Z");
    assert_eq!(buffer_history(&app, buffer).undo.len(), 3);
    let _ = drain_history(&mut app);

    app.world_mut().write_message(UndoRequest { buffer });
    app.update();
    assert_eq!(buffer_text(&app, buffer), "abc!?");
    assert_eq!(buffer_selection(&app, buffer).ranges[0].head, 5);
    assert_eq!(
        drain_history(&mut app),
        vec![HistoryChanged {
            buffer,
            undo_len: 2,
            redo_len: 1
        }]
    );

    app.world_mut().write_message(UndoRequest { buffer });
    app.update();
    assert_eq!(buffer_text(&app, buffer), "abc!");
    assert_eq!(buffer_selection(&app, buffer).ranges[0].head, 4);

    app.world_mut().write_message(UndoRequest { buffer });
    app.update();
    assert_eq!(buffer_text(&app, buffer), "abc");
    assert_eq!(buffer_history(&app, buffer).undo.len(), 0);
    assert_eq!(buffer_history(&app, buffer).redo.len(), 3);

    app.world_mut().write_message(UndoRequest { buffer });
    app.update();
    assert_eq!(buffer_text(&app, buffer), "abc");

    app.world_mut().write_message(RedoRequest { buffer });
    app.update();
    assert_eq!(buffer_text(&app, buffer), "abc!");
    assert_eq!(buffer_selection(&app, buffer).ranges[0].head, 4);

    let _ = drain_history(&mut app);
    send_edit(&mut app, buffer, "#", 0, 2510);
    assert_eq!(buffer_text(&app, buffer), "abc!#");
    assert_eq!(buffer_history(&app, buffer).redo.len(), 0);
    assert_eq!(buffer_history(&app, buffer).undo.len(), 2);
    assert_eq!(
        drain_history(&mut app),
        vec![HistoryChanged {
            buffer,
            undo_len: 2,
            redo_len: 0
        }]
    );

    app.world_mut().write_message(RedoRequest { buffer });
    app.update();
    assert_eq!(buffer_text(&app, buffer), "abc!#");

    app.world_mut().write_message(UndoRequest { buffer });
    app.update();
    assert_eq!(buffer_text(&app, buffer), "abc!");

    let snapshot_count = app
        .world_mut()
        .query::<(&HistorySnapshot, &ChildOf)>()
        .iter(app.world())
        .filter(|(_, parent)| parent.parent() == buffer)
        .count();
    let hist = buffer_history(&app, buffer);
    assert_eq!(snapshot_count, hist.undo.len() + hist.redo.len());
}

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn range(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() as usize) % bound
    }
}

#[derive(Clone)]
struct OracleSnap {
    text: String,
    ranges: Vec<CursorRange>,
    primary: usize,
    group_id: u64,
    timestamp_ms: u64,
}

struct StringOracle {
    text: String,
    ranges: Vec<CursorRange>,
    primary: usize,
    undo: Vec<OracleSnap>,
    redo: Vec<OracleSnap>,
    next_group_id: u64,
    max_entries: usize,
    coalesce_window_ms: u64,
}

impl StringOracle {
    fn new(text: &str, max_entries: usize, coalesce_window_ms: u64) -> Self {
        Self {
            text: text.to_owned(),
            ranges: vec![CursorRange::default()],
            primary: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            next_group_id: 0,
            max_entries,
            coalesce_window_ms,
        }
    }

    fn snap_byte(&self, offset: usize) -> usize {
        let mut idx = offset.min(self.text.len());
        while idx > 0 && !self.text.is_char_boundary(idx) {
            idx -= 1;
        }
        idx
    }

    fn byte_to_char(&self, byte_idx: usize) -> usize {
        self.text
            .get(..self.snap_byte(byte_idx))
            .expect("valid utf-8 prefix")
            .chars()
            .count()
    }

    fn char_to_byte(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map_or(self.text.len(), |(b, _)| b)
    }

    fn line_bounds(&self) -> Vec<(usize, usize)> {
        let mut lines = Vec::new();
        let bytes = self.text.as_bytes();
        let mut line_start = 0usize;
        let mut idx = 0usize;
        while idx < bytes.len() {
            if bytes[idx] == b'\n' {
                lines.push((line_start, idx));
                idx += 1;
                line_start = idx;
            } else if bytes[idx] == b'\r' {
                lines.push((line_start, idx));
                if bytes.get(idx + 1) == Some(&b'\n') {
                    idx += 2;
                } else {
                    idx += 1;
                }
                line_start = idx;
            } else {
                idx += 1;
            }
        }
        lines.push((line_start, bytes.len()));
        lines
    }

    fn line_of_byte(&self, byte_idx: usize) -> usize {
        let lines = self.line_bounds();
        let mut found = 0usize;
        for (i, &(start, _)) in lines.iter().enumerate() {
            if start <= byte_idx {
                found = i;
            } else {
                break;
            }
        }
        found
    }

    fn canonicalize(&mut self) {
        if self.ranges.is_empty() {
            self.ranges.push(CursorRange::default());
            self.primary = 0;
            return;
        }
        let primary_idx = self.primary.min(self.ranges.len() - 1);
        let mut tagged: Vec<(CursorRange, bool)> = self
            .ranges
            .iter()
            .enumerate()
            .map(|(i, r)| {
                (
                    CursorRange {
                        anchor: self.snap_byte(r.anchor),
                        head: self.snap_byte(r.head),
                        sticky_col: r.sticky_col,
                    },
                    i == primary_idx,
                )
            })
            .collect();
        tagged.sort_by_key(|(r, _)| (r.anchor.min(r.head), r.anchor.max(r.head)));
        let mut merged: Vec<(CursorRange, bool)> = Vec::new();
        for (curr, curr_primary) in tagged {
            let c_start = curr.anchor.min(curr.head);
            let c_end = curr.anchor.max(curr.head);
            if let Some((prev, prev_primary)) = merged.last_mut() {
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
                    continue;
                }
            }
            merged.push((curr, curr_primary));
        }
        self.ranges.clear();
        self.primary = 0;
        for (i, (r, is_primary)) in merged.into_iter().enumerate() {
            if is_primary {
                self.primary = i;
            }
            self.ranges.push(r);
        }
    }

    fn add_cursor(&mut self, offset: usize) {
        let pos = self.snap_byte(offset);
        self.ranges.push(CursorRange {
            anchor: pos,
            head: pos,
            sticky_col: None,
        });
        self.primary = self.ranges.len() - 1;
        self.canonicalize();
    }

    fn move_cursors(&mut self, motion: CursorMotion, extend: bool) {
        self.canonicalize();
        let total_chars = self.text.chars().count();
        let lines = self.line_bounds();
        let mut next = Vec::with_capacity(self.ranges.len());
        for r in &self.ranges {
            let head_char = self.byte_to_char(r.head);
            let (head, sticky_col) = match motion {
                CursorMotion::Left if !extend && r.anchor != r.head => (r.anchor.min(r.head), None),
                CursorMotion::Left => (self.char_to_byte(head_char.saturating_sub(1)), None),
                CursorMotion::Right if !extend && r.anchor != r.head => {
                    (r.anchor.max(r.head), None)
                }
                CursorMotion::Right => (self.char_to_byte((head_char + 1).min(total_chars)), None),
                CursorMotion::Up | CursorMotion::Down => {
                    let line = self.line_of_byte(r.head);
                    let (ls, _) = lines[line];
                    let col = self
                        .text
                        .get(ls..r.head)
                        .expect("valid line prefix")
                        .chars()
                        .count();
                    let desired = r.sticky_col.unwrap_or(col);
                    let target_line = if motion == CursorMotion::Up {
                        line.saturating_sub(1)
                    } else {
                        (line + 1).min(lines.len() - 1)
                    };
                    let (ts, te) = lines[target_line];
                    let target_slice = self.text.get(ts..te).expect("valid target line");
                    let target_col = desired.min(target_slice.chars().count());
                    let b = ts
                        + target_slice
                            .char_indices()
                            .nth(target_col)
                            .map_or(te - ts, |(off, _)| off);
                    (b, Some(desired))
                }
                CursorMotion::LineStart => (lines[self.line_of_byte(r.head)].0, None),
                CursorMotion::LineEnd => (lines[self.line_of_byte(r.head)].1, None),
                CursorMotion::DocStart => (0, None),
                CursorMotion::DocEnd => (self.text.len(), None),
            };
            next.push(CursorRange {
                anchor: if extend { r.anchor } else { head },
                head,
                sticky_col,
            });
        }
        self.ranges = next;
        self.canonicalize();
    }

    fn begin_transaction(&mut self) {
        self.next_group_id = self.next_group_id.wrapping_add(1);
    }

    fn apply_edit(&mut self, insert: &str, delete_backward: usize, timestamp_ms: u64) {
        if insert.is_empty() && delete_backward == 0 {
            return;
        }
        self.canonicalize();
        let mut spans: Vec<(usize, usize, bool)> = Vec::new();
        for (idx, r) in self.ranges.iter().enumerate() {
            let start_b = r.anchor.min(r.head);
            let end_b = r.anchor.max(r.head);
            let start_c = self.byte_to_char(start_b);
            let end_c = self.byte_to_char(end_b);
            let del_start_c = if start_c < end_c {
                if insert.is_empty() && delete_backward > 1 {
                    start_c.saturating_sub(delete_backward - 1)
                } else {
                    start_c
                }
            } else {
                start_c.saturating_sub(delete_backward)
            };
            let del_start_b = self.char_to_byte(del_start_c);
            let is_primary = idx == self.primary;
            if let Some(prev) = spans.last_mut()
                && (del_start_b < prev.1
                    || (del_start_b == prev.1 && (prev.0 == prev.1 || del_start_b == end_b)))
            {
                prev.0 = prev.0.min(del_start_b);
                prev.1 = prev.1.max(end_b);
                prev.2 = prev.2 || is_primary;
            } else {
                spans.push((del_start_b, end_b, is_primary));
            }
        }
        let has_mutation = !insert.is_empty() || spans.iter().any(|(s, e, _)| s < e);
        if !has_mutation {
            return;
        }
        let before_text = self.text.clone();
        let before_ranges = self.ranges.clone();
        let before_primary = self.primary;
        for &(start_b, end_b, _) in spans.iter().rev() {
            self.text.replace_range(start_b..end_b, insert);
        }
        let ins_len = insert.len() as isize;
        let mut delta = 0isize;
        self.ranges.clear();
        self.primary = 0;
        for (i, &(start_b, end_b, is_primary)) in spans.iter().enumerate() {
            let pos = (start_b as isize + delta + ins_len) as usize;
            delta += ins_len - (end_b - start_b) as isize;
            if is_primary {
                self.primary = i;
            }
            self.ranges.push(CursorRange {
                anchor: pos,
                head: pos,
                sticky_col: None,
            });
        }
        self.canonicalize();
        self.redo.clear();
        if self.max_entries == 0 {
            self.undo.clear();
            return;
        }
        let coalesced = if let Some(last) = self.undo.last_mut()
            && self.coalesce_window_ms > 0
            && last.group_id == self.next_group_id
            && timestamp_ms >= last.timestamp_ms
            && timestamp_ms - last.timestamp_ms <= self.coalesce_window_ms
        {
            last.timestamp_ms = timestamp_ms;
            true
        } else {
            false
        };
        if !coalesced {
            if self
                .undo
                .last()
                .is_some_and(|last| last.group_id == self.next_group_id)
            {
                self.next_group_id = self.next_group_id.wrapping_add(1);
            }
            self.undo.push(OracleSnap {
                text: before_text,
                ranges: before_ranges,
                primary: before_primary,
                group_id: self.next_group_id,
                timestamp_ms,
            });
            if self.undo.len() > self.max_entries {
                let excess = self.undo.len() - self.max_entries;
                self.undo.drain(0..excess);
            }
        }
    }

    fn undo(&mut self) {
        let Some(target) = self.undo.pop() else {
            return;
        };
        if self.max_entries > 0 {
            self.redo.push(OracleSnap {
                text: self.text.clone(),
                ranges: self.ranges.clone(),
                primary: self.primary,
                group_id: target.group_id,
                timestamp_ms: target.timestamp_ms,
            });
            if self.redo.len() > self.max_entries {
                let excess = self.redo.len() - self.max_entries;
                self.redo.drain(0..excess);
            }
        }
        self.text = target.text;
        self.ranges = target.ranges;
        self.primary = target.primary;
        self.canonicalize();
        self.next_group_id = self.next_group_id.wrapping_add(1);
    }

    fn redo(&mut self) {
        let Some(target) = self.redo.pop() else {
            return;
        };
        if self.max_entries > 0 {
            self.undo.push(OracleSnap {
                text: self.text.clone(),
                ranges: self.ranges.clone(),
                primary: self.primary,
                group_id: target.group_id,
                timestamp_ms: target.timestamp_ms,
            });
            if self.undo.len() > self.max_entries {
                let excess = self.undo.len() - self.max_entries;
                self.undo.drain(0..excess);
            }
        }
        self.text = target.text;
        self.ranges = target.ranges;
        self.primary = target.primary;
        self.canonicalize();
        self.next_group_id = self.next_group_id.wrapping_add(1);
    }
}

#[test]
fn deterministic_seeded_randomized_string_oracle_matches_multicursor_and_undo_redo() {
    let mut app = editor_app();
    let initial = "alpha\nbeta 🦀 gamma\n\ndelta café\r\nepsilon";
    let max_entries = 16;
    let coalesce_window_ms = 250;
    let buffer = app
        .world_mut()
        .spawn((
            RopeBuffer {
                rope: Rope::from(initial),
            },
            HistoryConfig {
                max_entries,
                coalesce_window_ms,
            },
        ))
        .id();
    let mut oracle = StringOracle::new(initial, max_entries, coalesce_window_ms);
    let mut rng = Rng(0x5eed_1126_c0de_cafe);
    let mut clock_ms = 0u64;
    let motions = [
        CursorMotion::Left,
        CursorMotion::Right,
        CursorMotion::Up,
        CursorMotion::Down,
        CursorMotion::LineStart,
        CursorMotion::LineEnd,
        CursorMotion::DocStart,
        CursorMotion::DocEnd,
    ];
    let snippets = ["x", "ab", "\n", "🦀", "é", "🚀\n", "★", ""];

    for step in 0..400usize {
        clock_ms += match rng.range(4) {
            0 => 50,
            1 => 120,
            2 => 300,
            _ => 0,
        };
        match rng.range(10) {
            0..=1 => {
                let offset = rng.range(oracle.text.len() + 3);
                app.world_mut()
                    .write_message(AddCursorRequest { buffer, offset });
                oracle.add_cursor(offset);
            }
            2..=3 => {
                let motion = motions[rng.range(motions.len())];
                let extend = rng.range(2) == 1;
                app.world_mut().write_message(MoveCursorsRequest {
                    buffer,
                    motion,
                    extend,
                });
                oracle.move_cursors(motion, extend);
            }
            4..=6 => {
                let insert = snippets[rng.range(snippets.len())].to_owned();
                let delete_backward = rng.range(4);
                app.world_mut().write_message(ApplyMultiEditRequest {
                    buffer,
                    insert: insert.clone(),
                    delete_backward,
                    timestamp_ms: clock_ms,
                });
                oracle.apply_edit(&insert, delete_backward, clock_ms);
            }
            7 => {
                app.world_mut()
                    .write_message(BeginTransactionRequest { buffer });
                oracle.begin_transaction();
            }
            8 => {
                app.world_mut().write_message(UndoRequest { buffer });
                oracle.undo();
            }
            _ => {
                app.world_mut().write_message(RedoRequest { buffer });
                oracle.redo();
            }
        }
        app.update();

        assert_eq!(
            buffer_text(&app, buffer),
            oracle.text,
            "rope text mismatch at step {step}"
        );
        let sel = buffer_selection(&app, buffer);
        assert_eq!(
            sel.ranges, oracle.ranges,
            "cursor ranges mismatch at step {step}"
        );
        assert_eq!(
            sel.primary, oracle.primary,
            "primary cursor mismatch at step {step}"
        );
        let hist = buffer_history(&app, buffer);
        assert_eq!(
            hist.undo.len(),
            oracle.undo.len(),
            "undo depth mismatch at step {step}"
        );
        assert_eq!(
            hist.redo.len(),
            oracle.redo.len(),
            "redo depth mismatch at step {step}"
        );
    }

    while !oracle.undo.is_empty() {
        app.world_mut().write_message(UndoRequest { buffer });
        oracle.undo();
        app.update();
        assert_eq!(buffer_text(&app, buffer), oracle.text);
        assert_eq!(buffer_selection(&app, buffer).ranges, oracle.ranges);
    }
    while !oracle.redo.is_empty() {
        app.world_mut().write_message(RedoRequest { buffer });
        oracle.redo();
        app.update();
        assert_eq!(buffer_text(&app, buffer), oracle.text);
        assert_eq!(buffer_selection(&app, buffer).ranges, oracle.ranges);
    }
}
