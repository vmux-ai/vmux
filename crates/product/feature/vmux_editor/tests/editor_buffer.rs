use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;

use vmux_editor::display_map::{
    BufferPoint, BufferPointOf, DisplayMapBuffer, DisplayPoint, DisplayPointOf, DisplayProjection,
    DisplayProjectionUpdated, DisplayRow, FoldCollapsed, FoldSpan, InlineBlock, InlineBlockKind,
    InlineBlockPlacement, SetSoftWrapRequest, SoftWrapConfig, ToggleFoldRequest,
};
use vmux_editor::rope::{
    AddCursorRequest, ApplyMultiEditRequest, BeginTransactionRequest, ByteLen, ByteToChar,
    ByteToLine, ByteToLspPoint, ByteToUtf16, CharLen, CharToByte, CharToLine, CharToUtf16,
    CursorMotion, CursorRange, CursorSelection, HistoryChanged, HistoryConfig, HistorySnapshot,
    HistoryStack, LineCount, LineSlice, LineToByte, LineToChar, LspPoint, LspPointToByte,
    MoveCursorsRequest, MultiEditApplied, RedoRequest, Rope, RopeBuffer, RopeInsert, RopeRemove,
    RopeSlice, UndoRequest, Utf16Len, Utf16ToByte, Utf16ToChar,
};
use vmux_editor::{EditorBuffer, EditorBufferPlugin};

fn buffer_app() -> App {
    let mut app = App::new();
    app.add_plugins(EditorBufferPlugin);
    app
}

fn drain_projection_updates(app: &mut App) -> Vec<DisplayProjectionUpdated> {
    app.world_mut()
        .resource_mut::<Messages<DisplayProjectionUpdated>>()
        .drain()
        .collect()
}

fn drain_edit_events(app: &mut App) -> Vec<MultiEditApplied> {
    app.world_mut()
        .resource_mut::<Messages<MultiEditApplied>>()
        .drain()
        .collect()
}

fn drain_history_events(app: &mut App) -> Vec<HistoryChanged> {
    app.world_mut()
        .resource_mut::<Messages<HistoryChanged>>()
        .drain()
        .collect()
}

fn rope_text(app: &App, entity: Entity) -> String {
    app.world()
        .get::<RopeBuffer>(entity)
        .expect("RopeBuffer")
        .rope
        .to_string()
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

fn send_move(app: &mut App, buffer: Entity, motion: CursorMotion, extend: bool) {
    app.world_mut().write_message(MoveCursorsRequest {
        buffer,
        motion,
        extend,
    });
    app.update();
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

fn line_content_char_len(rope: &Rope, line: u32) -> u32 {
    LineSlice::from((rope, line as usize))
        .0
        .into_iter()
        .filter(|ch| !matches!(ch, '\n' | '\r'))
        .count() as u32
}

struct Utf16Oracle {
    text: String,
    line_ranges: Vec<(usize, usize, usize)>,
}

impl Utf16Oracle {
    fn new(text: &str) -> Self {
        let mut line_ranges = Vec::new();
        let bytes = text.as_bytes();
        let mut start = 0usize;
        let mut idx = 0usize;
        while idx < bytes.len() {
            if bytes[idx] == b'\n' {
                line_ranges.push((start, idx, idx + 1));
                idx += 1;
                start = idx;
            } else if bytes[idx] == b'\r' {
                let end_with_break = if bytes.get(idx + 1) == Some(&b'\n') {
                    idx + 2
                } else {
                    idx + 1
                };
                line_ranges.push((start, idx, end_with_break));
                idx = end_with_break;
                start = idx;
            } else {
                idx += 1;
            }
        }
        line_ranges.push((start, bytes.len(), bytes.len()));
        Self {
            text: text.to_owned(),
            line_ranges,
        }
    }

    fn utf16_len(&self) -> usize {
        self.text.encode_utf16().count()
    }

    fn char_to_utf16(&self, char_idx: usize) -> usize {
        self.text.chars().take(char_idx).map(char::len_utf16).sum()
    }

    fn utf16_to_char(&self, utf16_idx: usize) -> usize {
        let mut chars = 0usize;
        let mut units = 0usize;
        for ch in self.text.chars() {
            let step = ch.len_utf16();
            if units + step <= utf16_idx {
                units += step;
                chars += 1;
            } else {
                break;
            }
        }
        chars
    }

    fn byte_to_utf16(&self, byte_idx: usize) -> usize {
        let clamped = byte_idx.min(self.text.len());
        let mut units = 0usize;
        for (start, ch) in self.text.char_indices() {
            if start + ch.len_utf8() <= clamped {
                units += ch.len_utf16();
            } else {
                break;
            }
        }
        units
    }

    fn utf16_to_byte(&self, utf16_idx: usize) -> usize {
        let mut bytes = 0usize;
        let mut units = 0usize;
        for ch in self.text.chars() {
            let step = ch.len_utf16();
            if units + step <= utf16_idx {
                units += step;
                bytes += ch.len_utf8();
            } else {
                break;
            }
        }
        bytes
    }

    fn byte_to_lsp_point(&self, byte_idx: usize) -> LspPoint {
        let mut snapped = byte_idx.min(self.text.len());
        while snapped > 0 && !self.text.is_char_boundary(snapped) {
            snapped -= 1;
        }
        let mut line = 0usize;
        for (idx, &(start, _, _)) in self.line_ranges.iter().enumerate() {
            if start <= snapped {
                line = idx;
            } else {
                break;
            }
        }
        let (line_start, content_end, _) = self.line_ranges[line];
        let clamped = snapped.min(content_end);
        let utf16_col = self
            .text
            .get(line_start..clamped)
            .expect("valid line slice")
            .encode_utf16()
            .count() as u32;
        LspPoint {
            line: line as u32,
            utf16_col,
        }
    }

    fn lsp_point_to_byte(&self, point: LspPoint) -> usize {
        let line = point.line as usize;
        let Some(&(line_start, content_end, _)) = self.line_ranges.get(line) else {
            return self.text.len();
        };
        let slice = self
            .text
            .get(line_start..content_end)
            .expect("valid line slice");
        let mut bytes = 0usize;
        let mut units = 0usize;
        for ch in slice.chars() {
            let step = ch.len_utf16();
            if units + step <= point.utf16_col as usize {
                units += step;
                bytes += ch.len_utf8();
            } else {
                break;
            }
        }
        line_start + bytes
    }
}

#[test]
fn large_buffer_edit_seek_and_cow_undo_redo_stay_exact_and_logarithmic() {
    const LINE_COUNT: usize = 100_000;
    let mut source = String::with_capacity(LINE_COUNT * 44);
    for idx in 0..LINE_COUNT {
        match idx % 4 {
            0 => source.push_str(&format!("line-{idx:06}: ascii payload value={idx}\n")),
            1 => source.push_str(&format!("line-{idx:06}: café résumé naïve\r\n")),
            2 => source.push_str(&format!("line-{idx:06}: 日本語テキスト_{idx}\n")),
            _ => source.push_str(&format!("line-{idx:06}: 🦀🚀 emoji_row_{idx}\n")),
        }
    }
    assert!(source.len() > 3_500_000);

    let mut rope = Rope::from(source.as_str());
    assert_eq!(ByteLen::from(&rope).0, source.len());
    assert_eq!(LineCount::from(&rope).0, LINE_COUNT + 1);
    assert_eq!(CharLen::from(&rope).0, source.chars().count());
    assert_eq!(Utf16Len::from(&rope).0, source.encode_utf16().count());

    let seek_start = Instant::now();
    for &probe_line in &[
        0usize,
        1,
        25_000,
        50_000,
        75_000,
        LINE_COUNT - 1,
        LINE_COUNT,
    ] {
        let line_byte = LineToByte::from((&rope, probe_line)).0;
        let line_char = LineToChar::from((&rope, probe_line)).0;
        assert_eq!(ByteToLine::from((&rope, line_byte)).0, probe_line);
        assert_eq!(CharToLine::from((&rope, line_char)).0, probe_line);
        assert_eq!(CharToByte::from((&rope, line_char)).0, line_byte);
        assert_eq!(ByteToChar::from((&rope, line_byte)).0, line_char);
        let u16_off = ByteToUtf16::from((&rope, line_byte)).0;
        assert_eq!(CharToUtf16::from((&rope, line_char)).0, u16_off);
        assert_eq!(Utf16ToByte::from((&rope, u16_off)).0, line_byte);
        assert_eq!(Utf16ToChar::from((&rope, u16_off)).0, line_char);
        let lsp = ByteToLspPoint::from((&rope, line_byte)).0;
        assert_eq!(
            lsp,
            LspPoint {
                line: probe_line as u32,
                utf16_col: 0
            }
        );
        assert_eq!(LspPointToByte::from((&rope, lsp)).0, line_byte);
    }
    assert_eq!(
        LineSlice::from((&rope, 50_003)).0.to_string(),
        "line-050003: 🦀🚀 emoji_row_50003\n"
    );

    let mid_char = LineToChar::from((&rope, 50_000)).0;
    let marker = "INSERTED_🦀_日本語\n";
    let _ = RopeInsert::from((&mut rope, mid_char, marker));
    assert_eq!(LineCount::from(&rope).0, LINE_COUNT + 2);
    assert_eq!(LineSlice::from((&rope, 50_000)).0.to_string(), marker);
    assert_eq!(
        LineSlice::from((&rope, 50_001)).0.to_string(),
        "line-050000: ascii payload value=50000\n"
    );
    let _ = RopeRemove::from((&mut rope, mid_char..mid_char + marker.chars().count()));
    assert_eq!(LineCount::from(&rope).0, LINE_COUNT + 1);
    assert_eq!(
        LineSlice::from((&rope, 50_000)).0.to_string(),
        "line-050000: ascii payload value=50000\n"
    );
    assert!(
        seek_start.elapsed() < Duration::from_secs(5),
        "large-buffer seek/edit took {:?}",
        seek_start.elapsed()
    );

    let mut app = buffer_app();
    let mid_byte = LineToByte::from((&rope, 50_000)).0;
    let end_byte = LineToByte::from((&rope, LINE_COUNT - 1)).0;
    let buffer = app
        .world_mut()
        .spawn((
            RopeBuffer { rope: rope.clone() },
            CursorSelection {
                ranges: vec![caret(0), caret(mid_byte), caret(end_byte)],
                primary: 1,
            },
            HistoryConfig::default(),
        ))
        .id();

    let edit_start = Instant::now();
    send_edit(&mut app, buffer, "[PATCH] ", 0, 1_000);
    {
        let edited = &app.world().get::<RopeBuffer>(buffer).expect("rope").rope;
        assert_eq!(
            LineSlice::from((edited, 0)).0.to_string(),
            "[PATCH] line-000000: ascii payload value=0\n"
        );
        assert_eq!(
            LineSlice::from((edited, 50_000)).0.to_string(),
            "[PATCH] line-050000: ascii payload value=50000\n"
        );
        assert_eq!(
            LineSlice::from((edited, LINE_COUNT - 1)).0.to_string(),
            "[PATCH] line-099999: 🦀🚀 emoji_row_99999\n"
        );
    }

    app.world_mut().write_message(UndoRequest { buffer });
    app.update();
    {
        let undone = &app.world().get::<RopeBuffer>(buffer).expect("rope").rope;
        assert_eq!(ByteLen::from(undone).0, source.len());
        assert_eq!(
            LineSlice::from((undone, 50_000)).0.to_string(),
            "line-050000: ascii payload value=50000\n"
        );
    }

    app.world_mut().write_message(RedoRequest { buffer });
    app.update();
    {
        let redone = &app.world().get::<RopeBuffer>(buffer).expect("rope").rope;
        assert_eq!(
            LineSlice::from((redone, 50_000)).0.to_string(),
            "[PATCH] line-050000: ascii payload value=50000\n"
        );
    }
    assert!(
        edit_start.elapsed() < Duration::from_secs(5),
        "large-buffer multi-cursor + CoW undo/redo took {:?}",
        edit_start.elapsed()
    );
}

#[test]
fn utf16_lsp_offset_roundtrips_match_oracle_across_ascii_cjk_emoji_and_crlf() {
    let samples = [
        "",
        "plain ascii\nsecond line",
        "héllo café\r\n日本語テスト\n🦀🚀🔥 end\r\n",
        "a🦀b👨‍👩‍👧‍👦c\r\n\r\n日本語é\rtail",
        "\r\n\n\r🦀\r\n",
    ];

    for sample in samples {
        let rope = Rope::from(sample);
        let oracle = Utf16Oracle::new(sample);

        assert_eq!(Utf16Len::from(&rope).0, oracle.utf16_len());
        let total_chars = CharLen::from(&rope).0;
        let total_bytes = ByteLen::from(&rope).0;
        let total_utf16 = Utf16Len::from(&rope).0;

        for ch_idx in 0..=total_chars + 2 {
            assert_eq!(
                CharToUtf16::from((&rope, ch_idx)).0,
                oracle.char_to_utf16(ch_idx),
                "CharToUtf16({ch_idx}) on {sample:?}"
            );
        }
        for byte_idx in 0..=total_bytes + 2 {
            assert_eq!(
                ByteToUtf16::from((&rope, byte_idx)).0,
                oracle.byte_to_utf16(byte_idx),
                "ByteToUtf16({byte_idx}) on {sample:?}"
            );
            assert_eq!(
                ByteToLspPoint::from((&rope, byte_idx)).0,
                oracle.byte_to_lsp_point(byte_idx),
                "ByteToLspPoint({byte_idx}) on {sample:?}"
            );
        }
        for utf16_idx in 0..=total_utf16 + 2 {
            assert_eq!(
                Utf16ToChar::from((&rope, utf16_idx)).0,
                oracle.utf16_to_char(utf16_idx),
                "Utf16ToChar({utf16_idx}) on {sample:?}"
            );
            assert_eq!(
                Utf16ToByte::from((&rope, utf16_idx)).0,
                oracle.utf16_to_byte(utf16_idx),
                "Utf16ToByte({utf16_idx}) on {sample:?}"
            );
        }

        let lines = LineCount::from(&rope).0;
        for line in 0..=lines + 1 {
            for col in 0..=16u32 {
                let point = LspPoint {
                    line: line as u32,
                    utf16_col: col,
                };
                assert_eq!(
                    LspPointToByte::from((&rope, point)).0,
                    oracle.lsp_point_to_byte(point),
                    "LspPointToByte({point:?}) on {sample:?}"
                );
            }
        }

        for (line_idx, &(start, content_end, _)) in oracle.line_ranges.iter().enumerate() {
            let line_str = sample.get(start..content_end).expect("valid line slice");
            for (rel_byte, _) in line_str.char_indices() {
                let byte = start + rel_byte;
                let lsp = ByteToLspPoint::from((&rope, byte)).0;
                assert_eq!(lsp.line, line_idx as u32);
                assert_eq!(LspPointToByte::from((&rope, lsp)).0, byte);
            }
            let eol_lsp = ByteToLspPoint::from((&rope, content_end)).0;
            assert_eq!(eol_lsp.line, line_idx as u32);
            assert_eq!(LspPointToByte::from((&rope, eol_lsp)).0, content_end);
        }

        if total_chars >= 2 {
            let slice = RopeSlice::from((&rope, 1..total_chars - 1));
            assert_eq!(
                Utf16Len::from(slice).0,
                slice.to_string().encode_utf16().count()
            );
        }
    }

    let mut app = buffer_app();
    let buffer = app
        .world_mut()
        .spawn((
            EditorBuffer,
            RopeBuffer {
                rope: Rope::from("let x = \"🦀\";\r\nlet y = \"日本語\";"),
            },
        ))
        .id();
    app.update();

    let after_crab = LspPointToByte::from((
        &app.world().get::<RopeBuffer>(buffer).expect("rope").rope,
        LspPoint {
            line: 0,
            utf16_col: 11,
        },
    ))
    .0;
    let mid_crab_surrogate = LspPointToByte::from((
        &app.world().get::<RopeBuffer>(buffer).expect("rope").rope,
        LspPoint {
            line: 0,
            utf16_col: 10,
        },
    ))
    .0;
    assert_eq!(mid_crab_surrogate, "let x = \"".len());
    assert_eq!(after_crab, "let x = \"🦀".len());

    app.world_mut()
        .get_mut::<CursorSelection>(buffer)
        .expect("selection")
        .ranges = vec![caret(after_crab)];
    send_edit(&mut app, buffer, "🚀", 0, 100);
    let updated_rope = &app.world().get::<RopeBuffer>(buffer).expect("rope").rope;
    assert_eq!(
        ByteToLspPoint::from((updated_rope, "let x = \"🦀🚀".len())).0,
        LspPoint {
            line: 0,
            utf16_col: 13
        }
    );
    assert_eq!(
        LspPointToByte::from((
            updated_rope,
            LspPoint {
                line: 1,
                utf16_col: 12
            }
        ))
        .0,
        "let x = \"🦀🚀\";\r\nlet y = \"日本語".len()
    );
}

#[test]
fn multicursor_sticky_column_dedup_and_grouped_cow_undo_redo_sync_projection() {
    let mut app = buffer_app();
    let initial = "0123456789\nab\n\n🦀é0123456\r\nend";
    let buffer = app
        .world_mut()
        .spawn((
            EditorBuffer,
            RopeBuffer {
                rope: Rope::from(initial),
            },
            HistoryConfig {
                max_entries: 8,
                coalesce_window_ms: 400,
            },
        ))
        .id();

    app.update();
    assert_eq!(
        drain_projection_updates(&mut app),
        vec![DisplayProjectionUpdated {
            buffer,
            total_rows: 5,
            revision: 1,
        }]
    );

    app.world_mut()
        .get_mut::<CursorSelection>(buffer)
        .expect("selection")
        .ranges = vec![caret(7)];
    send_move(&mut app, buffer, CursorMotion::Down, false);
    assert_eq!(
        app.world()
            .get::<CursorSelection>(buffer)
            .expect("selection")
            .ranges,
        vec![sticky_caret("0123456789\nab".len(), 7)]
    );
    send_move(&mut app, buffer, CursorMotion::Down, false);
    send_move(&mut app, buffer, CursorMotion::Down, false);
    let line3_col7 = "0123456789\nab\n\n🦀é01234".len();
    assert_eq!(
        app.world()
            .get::<CursorSelection>(buffer)
            .expect("selection")
            .ranges,
        vec![sticky_caret(line3_col7, 7)]
    );

    app.world_mut()
        .write_message(AddCursorRequest { buffer, offset: 0 });
    app.world_mut().write_message(AddCursorRequest {
        buffer,
        offset: line3_col7,
    });
    app.world_mut().write_message(AddCursorRequest {
        buffer,
        offset: initial.len(),
    });
    app.update();
    let sel_before_edits = app
        .world()
        .get::<CursorSelection>(buffer)
        .expect("selection")
        .clone();
    assert_eq!(sel_before_edits.ranges.len(), 3);
    assert_eq!(sel_before_edits.ranges[0].head, 0);
    assert_eq!(sel_before_edits.ranges[1].head, line3_col7);
    assert_eq!(sel_before_edits.ranges[2].head, initial.len());

    let _ = drain_edit_events(&mut app);
    let _ = drain_history_events(&mut app);
    let _ = drain_projection_updates(&mut app);

    send_edit(&mut app, buffer, "X", 0, 100);
    send_edit(&mut app, buffer, "Y", 0, 250);
    assert_eq!(
        rope_text(&app, buffer),
        "XY0123456789\nab\n\n🦀é01234XY56\r\nendXY"
    );
    assert_eq!(
        app.world()
            .get::<HistoryStack>(buffer)
            .expect("history")
            .undo
            .len(),
        1
    );
    assert_eq!(drain_edit_events(&mut app).len(), 2);
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(buffer)
            .expect("projection")
            .projected_revision,
        3
    );

    app.world_mut()
        .write_message(BeginTransactionRequest { buffer });
    send_edit(&mut app, buffer, "\n", 0, 300);
    assert_eq!(
        app.world()
            .get::<HistoryStack>(buffer)
            .expect("history")
            .undo
            .len(),
        2
    );
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(buffer)
            .expect("projection")
            .total_rows,
        8
    );

    let after_newlines = rope_text(&app, buffer);
    let sel_after_newlines = app
        .world()
        .get::<CursorSelection>(buffer)
        .expect("selection")
        .clone();

    app.world_mut().write_message(UndoRequest { buffer });
    app.update();
    assert_eq!(
        rope_text(&app, buffer),
        "XY0123456789\nab\n\n🦀é01234XY56\r\nendXY"
    );
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(buffer)
            .expect("projection")
            .total_rows,
        5
    );

    app.world_mut().write_message(UndoRequest { buffer });
    app.update();
    assert_eq!(rope_text(&app, buffer), initial);
    assert_eq!(
        app.world()
            .get::<CursorSelection>(buffer)
            .expect("selection")
            .ranges
            .iter()
            .map(|r| r.head)
            .collect::<Vec<_>>(),
        vec![0, line3_col7, initial.len()]
    );
    assert_eq!(
        app.world()
            .get::<DisplayMapBuffer>(buffer)
            .expect("display buffer")
            .rope
            .to_string(),
        initial
    );

    app.world_mut().write_message(RedoRequest { buffer });
    app.update();
    app.world_mut().write_message(RedoRequest { buffer });
    app.update();
    assert_eq!(rope_text(&app, buffer), after_newlines);
    assert_eq!(
        *app.world()
            .get::<CursorSelection>(buffer)
            .expect("selection"),
        sel_after_newlines
    );
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(buffer)
            .expect("projection")
            .total_rows,
        8
    );
    assert!(!drain_history_events(&mut app).is_empty());
}

#[test]
fn display_map_fold_wrap_inline_blocks_roundtrip_across_live_edits_undo_and_despawn() {
    let mut app = buffer_app();
    let initial = "top\nfn header()\n    body_one\n    body_two\n\tafter_日本語\nend";
    let buffer = app
        .world_mut()
        .spawn((
            EditorBuffer,
            RopeBuffer {
                rope: Rope::from(initial),
            },
            SoftWrapConfig {
                max_columns: Some(12),
                tab_width: 4,
            },
        ))
        .id();
    let fold = app
        .world_mut()
        .spawn((
            FoldSpan {
                start_line: 1,
                end_line: 3,
            },
            FoldCollapsed,
            ChildOf(buffer),
        ))
        .id();
    let diff_block = app
        .world_mut()
        .spawn((
            InlineBlock {
                anchor_line: 1,
                height_rows: 1,
                kind: InlineBlockKind::DiffHunk,
                placement: InlineBlockPlacement::Above,
            },
            ChildOf(buffer),
        ))
        .id();
    let hidden_diag = app
        .world_mut()
        .spawn((
            InlineBlock {
                anchor_line: 2,
                height_rows: 2,
                kind: InlineBlockKind::Diagnostic,
                placement: InlineBlockPlacement::Below,
            },
            ChildOf(buffer),
        ))
        .id();
    let suggestion = app
        .world_mut()
        .spawn((
            InlineBlock {
                anchor_line: 4,
                height_rows: 2,
                kind: InlineBlockKind::Suggestion,
                placement: InlineBlockPlacement::Below,
            },
            ChildOf(buffer),
        ))
        .id();

    app.update();
    let initial_updates = drain_projection_updates(&mut app);
    assert_eq!(initial_updates.len(), 1);
    assert_eq!(initial_updates[0].buffer, buffer);
    assert_eq!(initial_updates[0].revision, 1);

    app.update();
    assert!(drain_projection_updates(&mut app).is_empty());

    {
        let rope = &app.world().get::<RopeBuffer>(buffer).expect("rope").rope;
        let proj = app
            .world()
            .get::<DisplayProjection>(buffer)
            .expect("projection");
        assert_eq!(proj.projected_revision, 1);
        assert_eq!(
            proj.rows,
            vec![
                DisplayRow::Text {
                    buffer_line: 0,
                    start_col: 0,
                    end_col: 3,
                    folded_after: None,
                },
                DisplayRow::InlineBlock {
                    block: diff_block,
                    anchor_line: 1,
                    kind: InlineBlockKind::DiffHunk,
                    row_in_block: 0,
                },
                DisplayRow::Text {
                    buffer_line: 1,
                    start_col: 0,
                    end_col: 11,
                    folded_after: Some(2),
                },
                DisplayRow::Text {
                    buffer_line: 4,
                    start_col: 0,
                    end_col: 8,
                    folded_after: None,
                },
                DisplayRow::Text {
                    buffer_line: 4,
                    start_col: 8,
                    end_col: 10,
                    folded_after: None,
                },
                DisplayRow::InlineBlock {
                    block: suggestion,
                    anchor_line: 4,
                    kind: InlineBlockKind::Suggestion,
                    row_in_block: 0,
                },
                DisplayRow::InlineBlock {
                    block: suggestion,
                    anchor_line: 4,
                    kind: InlineBlockKind::Suggestion,
                    row_in_block: 1,
                },
                DisplayRow::Text {
                    buffer_line: 5,
                    start_col: 0,
                    end_col: 3,
                    folded_after: None,
                },
            ]
        );

        for visible_line in [0u32, 1, 4, 5] {
            let len = line_content_char_len(rope, visible_line);
            for col in 0..=len {
                let bp = BufferPoint {
                    line: visible_line,
                    col,
                };
                let dp = DisplayPoint::from(DisplayPointOf(proj, bp));
                assert_eq!(
                    Option::<BufferPoint>::from(BufferPointOf(proj, dp)),
                    Some(bp)
                );
            }
        }
        for hidden_line in [2u32, 3] {
            assert_eq!(
                DisplayPoint::from(DisplayPointOf(
                    proj,
                    BufferPoint {
                        line: hidden_line,
                        col: 4,
                    }
                )),
                DisplayPoint { row: 2, col: 11 }
            );
        }
        for block_row in [1u32, 5, 6] {
            assert_eq!(
                Option::<BufferPoint>::from(BufferPointOf(
                    proj,
                    DisplayPoint {
                        row: block_row,
                        col: 0,
                    }
                )),
                None
            );
        }
    }

    let line0_end = "top".len();
    app.world_mut()
        .get_mut::<CursorSelection>(buffer)
        .expect("selection")
        .ranges = vec![caret(line0_end)];
    send_edit(&mut app, buffer, "_日本語ワイド拡張", 0, 500);
    let edit_updates = drain_projection_updates(&mut app);
    assert_eq!(edit_updates.len(), 1);
    assert_eq!(edit_updates[0].revision, 2);
    assert_eq!(edit_updates[0].total_rows, 9);

    {
        let rope = &app.world().get::<RopeBuffer>(buffer).expect("rope").rope;
        let proj = app
            .world()
            .get::<DisplayProjection>(buffer)
            .expect("projection");
        assert_eq!(proj.projected_revision, 2);
        let len0 = line_content_char_len(rope, 0);
        for col in 0..=len0 {
            let bp = BufferPoint { line: 0, col };
            let dp = DisplayPoint::from(DisplayPointOf(proj, bp));
            assert_eq!(
                Option::<BufferPoint>::from(BufferPointOf(proj, dp)),
                Some(bp)
            );
        }
        assert_eq!(
            DisplayPoint::from(DisplayPointOf(proj, BufferPoint { line: 5, col: 2 })),
            DisplayPoint { row: 8, col: 2 }
        );
    }

    app.world_mut().write_message(ToggleFoldRequest { fold });
    app.update();
    let unfold_updates = drain_projection_updates(&mut app);
    assert_eq!(unfold_updates.len(), 1);
    assert_eq!(unfold_updates[0].revision, 2);
    assert_eq!(unfold_updates[0].total_rows, 13);
    assert!(app.world().get::<FoldCollapsed>(fold).is_none());

    {
        let proj = app
            .world()
            .get::<DisplayProjection>(buffer)
            .expect("projection");
        let hidden_diag_rows = proj
            .rows
            .iter()
            .filter(|row| {
                matches!(
                    row,
                    DisplayRow::InlineBlock { block, .. } if *block == hidden_diag
                )
            })
            .count();
        assert_eq!(hidden_diag_rows, 2);
    }

    app.world_mut().write_message(SetSoftWrapRequest {
        buffer,
        config: SoftWrapConfig {
            max_columns: None,
            tab_width: 4,
        },
    });
    app.world_mut().write_message(UndoRequest { buffer });
    app.update();
    let undo_updates = drain_projection_updates(&mut app);
    assert_eq!(undo_updates.len(), 1);
    assert_eq!(undo_updates[0].revision, 3);
    assert_eq!(rope_text(&app, buffer), initial);
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(buffer)
            .expect("projection")
            .total_rows,
        11
    );

    app.world_mut().write_message(RedoRequest { buffer });
    app.update();
    assert_eq!(
        app.world()
            .get::<DisplayProjection>(buffer)
            .expect("projection")
            .projected_revision,
        4
    );

    let snapshot_entities: Vec<Entity> = app
        .world_mut()
        .query_filtered::<Entity, With<HistorySnapshot>>()
        .iter(app.world())
        .collect();
    assert!(!snapshot_entities.is_empty());

    app.world_mut().entity_mut(buffer).despawn();
    for entity in [fold, diff_block, hidden_diag, suggestion]
        .into_iter()
        .chain(snapshot_entities)
    {
        assert!(
            app.world().get_entity(entity).is_err(),
            "child entity {entity:?} must cascade-despawn with EditorBuffer"
        );
    }
}
