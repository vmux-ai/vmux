#![cfg(feature = "host")]

use std::time::Duration;

use bevy_app::App;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::{ChildOf, Entity};
use vmux_ecs::time::{Clock, ClockAdvanced};
use vmux_terminal::grid::{
    CellFlags, CommandBlock, CommandBlockCompleted, CommandBlockPhase, HyperlinkSpan,
    TerminalBytesReceived, TerminalGrid, TerminalGridPlugin, TerminalModes, TerminalParser,
    TerminalResizeRequest, TerminalRow, TerminalSize, TerminalWriteReply,
};

fn spawn_terminal(app: &mut App, cols: u16, rows: u16, max_scrollback: usize) -> Entity {
    let size = TerminalSize { cols, rows };
    app.world_mut()
        .spawn((
            TerminalGrid::from((cols, rows, max_scrollback)),
            TerminalParser::default(),
            TerminalModes::default(),
            size,
        ))
        .id()
}

fn row_text(row: &TerminalRow) -> String {
    let mut out = String::new();
    for cell in &row.cells {
        if (cell.flags & (CellFlags::WIDE_CHAR_SPACER | CellFlags::LEADING_WIDE_CHAR_SPACER))
            != CellFlags::EMPTY
        {
            continue;
        }
        out.push(cell.ch);
    }
    out.trim_end().to_string()
}

fn feed(app: &mut App, terminal: Entity, bytes: &[u8]) {
    app.world_mut().write_message(TerminalBytesReceived {
        terminal,
        bytes: bytes.to_vec(),
    });
    app.update();
}

#[test]
fn osc_133_full_lifecycle_across_frames_and_single_chunk() {
    let mut app = App::new();
    app.add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 40, 10, 100);

    feed(&mut app, terminal, b"\x1b]133;A\x07$ ");
    let blocks: Vec<(Entity, &ChildOf, &CommandBlock)> = app
        .world_mut()
        .query::<(Entity, &ChildOf, &CommandBlock)>()
        .iter(app.world())
        .collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].1.0, terminal);
    assert_eq!(blocks[0].2.phase, CommandBlockPhase::Prompt);
    assert_eq!(blocks[0].2.prompt_row, 0);
    let block_entity = blocks[0].0;

    feed(&mut app, terminal, b"\x1b]133;B\x07cargo test\r\n");
    let block = app
        .world()
        .get::<CommandBlock>(block_entity)
        .expect("block exists");
    assert_eq!(block.phase, CommandBlockPhase::Input);
    assert_eq!(block.command_start_row, 0);
    assert_eq!(block.command_start_col, 2);

    feed(
        &mut app,
        terminal,
        b"\x1b]133;C\x07running 3 tests\r\nok\r\n",
    );
    let block = app
        .world()
        .get::<CommandBlock>(block_entity)
        .expect("block exists");
    assert_eq!(block.phase, CommandBlockPhase::Output);
    assert_eq!(block.command_text, "cargo test");
    assert_eq!(block.output_start_row, Some(1));

    feed(&mut app, terminal, b"\x1b]133;D;0\x07");
    let block = app
        .world()
        .get::<CommandBlock>(block_entity)
        .expect("block exists");
    assert_eq!(block.phase, CommandBlockPhase::Completed);
    assert_eq!(block.exit_code, Some(0));
    assert_eq!(block.output_end_row, Some(3));

    let completed: Vec<CommandBlockCompleted> = app
        .world()
        .resource::<Messages<CommandBlockCompleted>>()
        .iter_current_update_messages()
        .cloned()
        .collect();
    assert_eq!(
        completed,
        vec![CommandBlockCompleted {
            terminal,
            block: block_entity,
            exit_code: Some(0),
        }]
    );

    feed(
        &mut app,
        terminal,
        b"\x1b]133;A\x07$ \x1b]133;B\x07false\r\n\x1b]133;C\x07err\r\n\x1b]133;D;1\x07",
    );
    let mut all_blocks: Vec<CommandBlock> = app
        .world_mut()
        .query::<&CommandBlock>()
        .iter(app.world())
        .cloned()
        .collect();
    all_blocks.sort_by_key(|b| b.prompt_row);
    assert_eq!(all_blocks.len(), 2);
    assert_eq!(all_blocks[1].command_text, "false");
    assert_eq!(all_blocks[1].exit_code, Some(1));
    assert_eq!(all_blocks[1].phase, CommandBlockPhase::Completed);
    let completed: Vec<CommandBlockCompleted> = app
        .world()
        .resource::<Messages<CommandBlockCompleted>>()
        .iter_current_update_messages()
        .cloned()
        .collect();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].exit_code, Some(1));
}

#[test]
fn osc_8_hyperlinks_and_osc_title_create_child_spans() {
    let mut app = App::new();
    app.add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 12, 4, 50);

    feed(
        &mut app,
        terminal,
        b"\x1b]2;Vmux Shell\x07go \x1b]8;id=docs;https://vmux.ai\x07click\x1b]8;;\x07!",
    );
    let grid = app
        .world()
        .get::<TerminalGrid>(terminal)
        .expect("grid exists");
    assert_eq!(grid.title.as_deref(), Some("Vmux Shell"));

    feed(
        &mut app,
        terminal,
        b"\r\n0123456789\x1b]8;;https://wrap.dev\x07ABCD\x1b]8;;\x07",
    );
    let mut spans: Vec<(Entity, HyperlinkSpan)> = app
        .world_mut()
        .query::<(&ChildOf, &HyperlinkSpan)>()
        .iter(app.world())
        .map(|(child_of, span)| (child_of.0, span.clone()))
        .collect();
    spans.sort_by_key(|(_, s)| (s.row, s.start_col));
    assert_eq!(spans.len(), 3);
    assert!(spans.iter().all(|(parent, _)| *parent == terminal));
    assert_eq!(
        spans[0].1,
        HyperlinkSpan {
            row: 0,
            start_col: 3,
            end_col: 8,
            url: "https://vmux.ai".to_string(),
            id: Some("docs".to_string()),
        }
    );
    assert_eq!(
        spans[1].1,
        HyperlinkSpan {
            row: 1,
            start_col: 10,
            end_col: 12,
            url: "https://wrap.dev".to_string(),
            id: None,
        }
    );
    assert_eq!(
        spans[2].1,
        HyperlinkSpan {
            row: 2,
            start_col: 0,
            end_col: 2,
            url: "https://wrap.dev".to_string(),
            id: None,
        }
    );
}

#[test]
fn mode_2026_buffers_atomically_and_flushes_on_clock_timeout() {
    let clock = Clock::from(1_000);
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 30, 4, 50);

    feed(&mut app, terminal, b"\x1b[?2026hPartial ");
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    let modes = app.world().get::<TerminalModes>(terminal).expect("modes");
    assert!(modes.sync_output_2026);
    assert_eq!(row_text(&grid.primary.rows[0]), "");
    assert_eq!(grid.sync_pending_bytes, b"Partial ");

    feed(&mut app, terminal, b"Frame\x1b[?202");
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    assert_eq!(row_text(&grid.primary.rows[0]), "");

    feed(&mut app, terminal, b"6l");
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    let modes = app.world().get::<TerminalModes>(terminal).expect("modes");
    assert!(!modes.sync_output_2026);
    assert!(grid.sync_pending_bytes.is_empty());
    assert_eq!(row_text(&grid.primary.rows[0]), "Partial Frame");

    feed(&mut app, terminal, b"\r\n\x1b[?2026hStuckFrame");
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    assert_eq!(row_text(&grid.primary.rows[1]), "");

    let _ = ClockAdvanced::from((&*clock, Duration::from_millis(600)));
    app.update();
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    let modes = app.world().get::<TerminalModes>(terminal).expect("modes");
    assert!(!modes.sync_output_2026);
    assert!(grid.sync_pending_bytes.is_empty());
    assert_eq!(row_text(&grid.primary.rows[1]), "StuckFrame");
}

#[test]
fn soft_wrap_resize_reflow_preserves_lines_and_cursor_while_alt_clamps() {
    let mut app = App::new();
    app.add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 10, 4, 50);

    feed(&mut app, terminal, b"ABCDEFGHIJKL");
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    assert_eq!(row_text(&grid.primary.rows[0]), "ABCDEFGHIJ");
    assert_eq!(row_text(&grid.primary.rows[1]), "KL");
    assert_eq!((grid.primary.cursor.row, grid.primary.cursor.col), (1, 2));

    app.world_mut().write_message(TerminalResizeRequest {
        terminal,
        cols: 6,
        rows: 4,
    });
    app.update();
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    let size = app.world().get::<TerminalSize>(terminal).expect("size");
    assert_eq!(*size, TerminalSize { cols: 6, rows: 4 });
    assert_eq!(row_text(&grid.primary.rows[0]), "ABCDEF");
    assert_eq!(row_text(&grid.primary.rows[1]), "GHIJKL");
    assert_eq!(grid.primary.cursor.row, 1);

    app.world_mut().write_message(TerminalResizeRequest {
        terminal,
        cols: 16,
        rows: 4,
    });
    app.update();
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    assert_eq!(row_text(&grid.primary.rows[0]), "ABCDEFGHIJKL");
    assert_eq!((grid.primary.cursor.row, grid.primary.cursor.col), (0, 12));

    feed(&mut app, terminal, b"\x1b[?1049h\x1b[HALT_CONTENT_1234");
    app.world_mut().write_message(TerminalResizeRequest {
        terminal,
        cols: 8,
        rows: 2,
    });
    app.update();
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    assert_eq!(grid.alternate.rows.len(), 2);
    assert_eq!(row_text(&grid.alternate.rows[0]), "ALT_CONT");
    assert!(grid.alternate.cursor.row < 2);
    assert!(grid.alternate.cursor.col < 8);
}

#[test]
fn bounded_scrollback_eviction_dsr_da_and_dirty_lines() {
    let mut app = App::new();
    app.add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 20, 3, 4);

    for i in 0..10 {
        feed(&mut app, terminal, format!("line-{i}\r\n").as_bytes());
    }
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    assert_eq!(grid.scrollback.len(), 4);
    assert_eq!(grid.scrollback_evicted, 4);
    assert_eq!(row_text(&grid.scrollback[0]), "line-4");
    assert_eq!(row_text(&grid.scrollback[3]), "line-7");
    assert_eq!(row_text(&grid.primary.rows[0]), "line-8");
    assert_eq!(row_text(&grid.primary.rows[1]), "line-9");

    feed(&mut app, terminal, b"\x1b[3J");
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    assert!(grid.scrollback.is_empty());

    {
        let mut grid = app
            .world_mut()
            .get_mut::<TerminalGrid>(terminal)
            .expect("grid");
        grid.dirty_lines.fill(0);
    }
    feed(&mut app, terminal, b"\x1b[2;4H!\x1b[5n\x1b[6n\x1b[c");
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    assert_eq!(grid.dirty_lines[0] & (1u64 << 1), 1u64 << 1);
    assert_eq!(grid.dirty_lines[0] & (1u64 << 0), 0);

    let replies: Vec<Vec<u8>> = app
        .world()
        .resource::<Messages<TerminalWriteReply>>()
        .iter_current_update_messages()
        .map(|m| m.bytes.clone())
        .collect();
    assert_eq!(
        replies,
        vec![
            b"\x1b[0n".to_vec(),
            b"\x1b[2;5R".to_vec(),
            b"\x1b[?6c".to_vec(),
        ]
    );
}

#[test]
fn kitty_keyboard_stack_and_modes_work_across_alt_screen() {
    let mut app = App::new();
    app.add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 20, 4, 10);

    feed(
        &mut app,
        terminal,
        b"\x1b[?2004h\x1b[?2027h\x1b[?1h\x1b[>3u\x1b[?u",
    );
    let modes = app.world().get::<TerminalModes>(terminal).expect("modes");
    assert!(modes.bracketed_paste);
    assert!(modes.grapheme_clusters_2027);
    assert!(modes.app_cursor_keys);
    assert_eq!(modes.kitty_keyboard_flags, 3);
    let replies: Vec<Vec<u8>> = app
        .world()
        .resource::<Messages<TerminalWriteReply>>()
        .iter_current_update_messages()
        .map(|m| m.bytes.clone())
        .collect();
    assert_eq!(replies, vec![b"\x1b[?3u".to_vec()]);

    feed(
        &mut app,
        terminal,
        b"\x1b[?1049h\x1b[>5u\x1b[?1049l\x1b[<1u",
    );
    let modes = app.world().get::<TerminalModes>(terminal).expect("modes");
    assert!(!modes.alt_screen);
    assert_eq!(modes.kitty_keyboard_flags, 0);
}
