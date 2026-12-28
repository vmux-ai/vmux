#![cfg(feature = "host")]

use bevy_app::App;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::{ChildOf, Entity};
use vmux_terminal::grid::{
    CellFlags, InlineImage, InlineImageAnchor, InlineImageBudget, InlineImageFormat,
    KITTY_FLAG_DISAMBIGUATE, KITTY_FLAG_REPORT_ALL_KEYS, KITTY_FLAG_REPORT_EVENTS,
    KITTY_KEYBOARD_MAX_STACK_DEPTH, KittyKey, KittyKeyEncoded, KittyKeyEventType, KittyKeyInput,
    KittyKeyModifiers, TerminalBytesReceived, TerminalGrid, TerminalGridPlugin, TerminalModes,
    TerminalParser, TerminalRow, TerminalSize, TerminalWriteReply,
};

fn spawn_terminal(app: &mut App, cols: u16, rows: u16, budget: Option<usize>) -> Entity {
    let size = TerminalSize { cols, rows };
    let entity = app
        .world_mut()
        .spawn((
            TerminalGrid::from((cols, rows, 100)),
            TerminalParser::default(),
            TerminalModes::default(),
            size,
        ))
        .id();
    if let Some(max_total_bytes) = budget {
        app.world_mut()
            .entity_mut(entity)
            .insert(InlineImageBudget { max_total_bytes });
    }
    entity
}

fn feed(app: &mut App, terminal: Entity, bytes: &[u8]) {
    app.world_mut().write_message(TerminalBytesReceived {
        terminal,
        bytes: bytes.to_vec(),
    });
    app.update();
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        out.push(TABLE[usize::from(b0 >> 2)] as char);
        out.push(TABLE[usize::from(((b0 & 0x03) << 4) | (b1 >> 4))] as char);
        if chunk.len() > 1 {
            out.push(TABLE[usize::from(((b1 & 0x0F) << 2) | (b2 >> 6))] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[usize::from(b2 & 0x3F)] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn collect_images(app: &mut App, terminal: Entity) -> Vec<(InlineImage, InlineImageAnchor)> {
    let mut items: Vec<(InlineImage, InlineImageAnchor)> = app
        .world_mut()
        .query::<(&ChildOf, &InlineImage, &InlineImageAnchor)>()
        .iter(app.world())
        .filter(|(parent, _, _)| parent.0 == terminal)
        .map(|(_, image, anchor)| (image.clone(), *anchor))
        .collect();
    items.sort_by_key(|(img, _)| img.sequence);
    items
}

fn collect_replies(app: &App) -> Vec<Vec<u8>> {
    app.world()
        .resource::<Messages<TerminalWriteReply>>()
        .iter_current_update_messages()
        .map(|m| m.bytes.clone())
        .collect()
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

#[test]
fn kitty_graphics_single_rgb_and_rgba_transmit_display_and_quiet_modes() {
    let mut app = App::new();
    app.add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 40, 10, None);

    let rgb_payload = encode_base64(&[255, 0, 128, 10, 20, 30]);
    let seq = format!("\x1b[2;4H\x1b_Ga=T,f=24,s=2,v=1,i=1;{rgb_payload}\x1b\\");
    feed(&mut app, terminal, seq.as_bytes());

    let images = collect_images(&mut app, terminal);
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].0.image_id, 1);
    assert_eq!(images[0].0.format, InlineImageFormat::KittyGraphics);
    assert_eq!((images[0].0.width, images[0].0.height), (2, 1));
    assert_eq!(
        images[0].0.rgba_bytes,
        vec![255, 0, 128, 255, 10, 20, 30, 255]
    );
    assert_eq!(images[0].1.row, 1);
    assert_eq!(images[0].1.col, 3);
    assert_eq!(images[0].1.cell_cols, 1);
    assert_eq!(images[0].1.cell_rows, 1);
    assert_eq!(collect_replies(&app), vec![b"\x1b_Gi=1;OK\x1b\\".to_vec()]);

    let rgba_payload = encode_base64(&[1, 2, 3, 128, 4, 5, 6, 64]);
    let seq2 = format!("\x1b_Ga=T,f=32,s=1,v=2,i=2,c=4,r=2,q=1;{rgba_payload}\x1b\\");
    feed(&mut app, terminal, seq2.as_bytes());

    let images = collect_images(&mut app, terminal);
    assert_eq!(images.len(), 2);
    assert_eq!(images[1].0.image_id, 2);
    assert_eq!((images[1].0.width, images[1].0.height), (1, 2));
    assert_eq!(images[1].0.rgba_bytes, vec![1, 2, 3, 128, 4, 5, 6, 64]);
    assert_eq!(images[1].1.cell_cols, 4);
    assert_eq!(images[1].1.cell_rows, 2);
    assert!(collect_replies(&app).is_empty());

    feed(
        &mut app,
        terminal,
        b"\x1b_Ga=t,f=24,s=1,v=1,i=3,q=2;!!!\x1b\\",
    );
    assert_eq!(collect_images(&mut app, terminal).len(), 2);
    assert!(collect_replies(&app).is_empty());
}

#[test]
fn kitty_graphics_chunked_transfer_and_deletes_across_split_messages() {
    let mut app = App::new();
    app.add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 40, 10, None);

    let full_b64 = encode_base64(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let (part1, part2) = full_b64.split_at(6);

    feed(&mut app, terminal, b"Hi\x1b");
    feed(
        &mut app,
        terminal,
        format!("_Ga=T,f=32,s=2,v=1,i=7,m=1;{part1}\x1b").as_bytes(),
    );
    assert!(collect_images(&mut app, terminal).is_empty());

    feed(
        &mut app,
        terminal,
        format!("\\\x1b_Gm=0;{part2}\x1b\\!").as_bytes(),
    );
    let images = collect_images(&mut app, terminal);
    assert_eq!(images.len(), 1);
    assert_eq!(images[0].0.image_id, 7);
    assert_eq!(images[0].0.rgba_bytes, vec![1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(collect_replies(&app), vec![b"\x1b_Gi=7;OK\x1b\\".to_vec()]);
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    assert_eq!(row_text(&grid.primary.rows[0]), "Hi!");

    let pixel = encode_base64(&[9, 8, 7, 255]);
    feed(
        &mut app,
        terminal,
        format!(
            "\x1b_Ga=t,f=32,s=1,v=1,i=8,q=1;{pixel}\x1b\\\x1b_Ga=t,f=32,s=1,v=1,i=9,q=1;{pixel}\x1b\\"
        )
        .as_bytes(),
    );
    assert_eq!(collect_images(&mut app, terminal).len(), 3);

    feed(&mut app, terminal, b"\x1b_Ga=d,d=i,i=7\x1b\\");
    let remaining_ids: Vec<u32> = collect_images(&mut app, terminal)
        .into_iter()
        .map(|(img, _)| img.image_id)
        .collect();
    assert_eq!(remaining_ids, vec![8, 9]);

    feed(&mut app, terminal, b"\x1b_Ga=d,d=a\x1b\\");
    assert!(collect_images(&mut app, terminal).is_empty());
}

#[test]
fn sixel_dcs_decodes_palette_repeat_newline_and_carriage_return_into_rgba() {
    let mut app = App::new();
    app.add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 40, 10, None);

    let sixel = b"\x1b[3;6H\x1bPq\"1;1;4;12#1;2;100;0;0!4~-#2;2;0;100;0~~$#3;2;0;0;100@@\x1b\\";
    feed(&mut app, terminal, sixel);

    let images = collect_images(&mut app, terminal);
    assert_eq!(images.len(), 1);
    let (img, anchor) = &images[0];
    assert_eq!(img.format, InlineImageFormat::Sixel);
    assert_eq!((img.width, img.height), (4, 12));
    assert_eq!(anchor.row, 2);
    assert_eq!(anchor.col, 5);
    assert_eq!(img.rgba_bytes.len(), 4 * 12 * 4);

    let px = |x: usize, y: usize| -> [u8; 4] {
        let idx = (y * 4 + x) * 4;
        [
            img.rgba_bytes[idx],
            img.rgba_bytes[idx + 1],
            img.rgba_bytes[idx + 2],
            img.rgba_bytes[idx + 3],
        ]
    };
    assert_eq!(px(0, 0), [255, 0, 0, 255]);
    assert_eq!(px(3, 5), [255, 0, 0, 255]);
    assert_eq!(px(0, 6), [0, 0, 255, 255]);
    assert_eq!(px(1, 6), [0, 0, 255, 255]);
    assert_eq!(px(0, 7), [0, 255, 0, 255]);
    assert_eq!(px(1, 11), [0, 255, 0, 255]);
    assert_eq!(px(2, 6), [0, 0, 0, 0]);
    assert_eq!(px(3, 11), [0, 0, 0, 0]);
}

#[test]
fn inline_image_budget_evicts_oldest_deterministically_and_drops_oversized() {
    let mut app = App::new();
    app.add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 40, 10, Some(32));

    let img_16 = encode_base64(&[42u8; 16]);
    for id in 1u32..=3 {
        let seq = format!("\x1b_Ga=T,f=32,s=2,v=2,i={id},q=1;{img_16}\x1b\\");
        feed(&mut app, terminal, seq.as_bytes());
    }

    let images = collect_images(&mut app, terminal);
    let ids: Vec<u32> = images.iter().map(|(img, _)| img.image_id).collect();
    let total_bytes: usize = images.iter().map(|(img, _)| img.rgba_bytes.len()).sum();
    assert_eq!(ids, vec![2, 3]);
    assert_eq!(total_bytes, 32);

    let img_36 = encode_base64(&[99u8; 36]);
    let oversized = format!("\x1b_Ga=T,f=32,s=3,v=3,i=4,q=1;{img_36}\x1b\\");
    feed(&mut app, terminal, oversized.as_bytes());

    let after_oversized: Vec<u32> = collect_images(&mut app, terminal)
        .into_iter()
        .map(|(img, _)| img.image_id)
        .collect();
    assert_eq!(after_oversized, vec![2, 3]);

    let img_32 = encode_base64(&[7u8; 32]);
    let full_cap = format!("\x1b_Ga=T,f=32,s=4,v=2,i=5,q=1;{img_32}\x1b\\");
    feed(&mut app, terminal, full_cap.as_bytes());

    let final_ids: Vec<u32> = collect_images(&mut app, terminal)
        .into_iter()
        .map(|(img, _)| img.image_id)
        .collect();
    assert_eq!(final_ids, vec![5]);
}

#[test]
fn kitty_keyboard_stack_isolation_modes_bounds_and_key_encoder() {
    let mut app = App::new();
    app.add_plugins(TerminalGridPlugin);
    let terminal = spawn_terminal(&mut app, 40, 10, None);

    feed(
        &mut app,
        terminal,
        b"\x1b[>1u\x1b[>3u\x1b[?u\x1b[=8;2u\x1b[?u\x1b[=2;3u\x1b[?u\x1b[=5;1u\x1b[?u\x1b[<1u\x1b[?u",
    );
    assert_eq!(
        collect_replies(&app),
        vec![
            b"\x1b[?3u".to_vec(),
            b"\x1b[?11u".to_vec(),
            b"\x1b[?9u".to_vec(),
            b"\x1b[?5u".to_vec(),
            b"\x1b[?1u".to_vec(),
        ]
    );

    feed(&mut app, terminal, b"\x1b[?1049h\x1b[?u\x1b[>7u\x1b[?u");
    assert_eq!(
        collect_replies(&app),
        vec![b"\x1b[?0u".to_vec(), b"\x1b[?7u".to_vec()]
    );
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    assert_eq!(grid.primary.kitty_keyboard_stack, vec![1]);
    assert_eq!(grid.alternate.kitty_keyboard_stack, vec![7]);

    feed(&mut app, terminal, b"\x1b[?1049l\x1b[?u");
    assert_eq!(collect_replies(&app), vec![b"\x1b[?1u".to_vec()]);

    let mut overflow_seq = Vec::new();
    for idx in 0..40u8 {
        overflow_seq.extend_from_slice(format!("\x1b[>{}u", idx % 31).as_bytes());
    }
    feed(&mut app, terminal, &overflow_seq);
    let grid = app.world().get::<TerminalGrid>(terminal).expect("grid");
    let modes = app.world().get::<TerminalModes>(terminal).expect("modes");
    assert_eq!(
        grid.primary.kitty_keyboard_stack.len(),
        KITTY_KEYBOARD_MAX_STACK_DEPTH
    );
    assert_eq!(modes.kitty_keyboard_flags, 39 % 31);

    let disambig = KITTY_FLAG_DISAMBIGUATE;
    let disambig_events = KITTY_FLAG_DISAMBIGUATE | KITTY_FLAG_REPORT_EVENTS;
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Escape,
            modifiers: KittyKeyModifiers::NONE,
            event_type: KittyKeyEventType::Press,
            flags: disambig,
        })
        .0,
        b"\x1b[27u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Escape,
            modifiers: KittyKeyModifiers::NONE,
            event_type: KittyKeyEventType::Press,
            flags: 0,
        })
        .0,
        b"\x1b"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Char('a'),
            modifiers: KittyKeyModifiers::CTRL,
            event_type: KittyKeyEventType::Press,
            flags: disambig,
        })
        .0,
        b"\x1b[97;5u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Char('a'),
            modifiers: KittyKeyModifiers::ALT,
            event_type: KittyKeyEventType::Press,
            flags: disambig,
        })
        .0,
        b"\x1b[97;3u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Char('a'),
            modifiers: KittyKeyModifiers::SUPER,
            event_type: KittyKeyEventType::Press,
            flags: disambig,
        })
        .0,
        b"\x1b[97;9u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Char('a'),
            modifiers: KittyKeyModifiers::CTRL | KittyKeyModifiers::SHIFT,
            event_type: KittyKeyEventType::Press,
            flags: disambig,
        })
        .0,
        b"\x1b[97;6u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Enter,
            modifiers: KittyKeyModifiers::SHIFT,
            event_type: KittyKeyEventType::Press,
            flags: disambig,
        })
        .0,
        b"\x1b[13;2u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Tab,
            modifiers: KittyKeyModifiers::CTRL,
            event_type: KittyKeyEventType::Press,
            flags: disambig,
        })
        .0,
        b"\x1b[9;5u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Backspace,
            modifiers: KittyKeyModifiers::CTRL,
            event_type: KittyKeyEventType::Press,
            flags: disambig,
        })
        .0,
        b"\x1b[127;5u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Char('a'),
            modifiers: KittyKeyModifiers::NONE,
            event_type: KittyKeyEventType::Press,
            flags: disambig,
        })
        .0,
        b"a"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Char('a'),
            modifiers: KittyKeyModifiers::NONE,
            event_type: KittyKeyEventType::Press,
            flags: KITTY_FLAG_REPORT_ALL_KEYS,
        })
        .0,
        b"\x1b[97u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Char('a'),
            modifiers: KittyKeyModifiers::CTRL,
            event_type: KittyKeyEventType::Repeat,
            flags: disambig_events,
        })
        .0,
        b"\x1b[97;5:2u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Char('a'),
            modifiers: KittyKeyModifiers::NONE,
            event_type: KittyKeyEventType::Release,
            flags: disambig_events,
        })
        .0,
        b"\x1b[97;1:3u"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Char('a'),
            modifiers: KittyKeyModifiers::NONE,
            event_type: KittyKeyEventType::Release,
            flags: disambig,
        })
        .0,
        b""
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Up,
            modifiers: KittyKeyModifiers::SHIFT,
            event_type: KittyKeyEventType::Press,
            flags: disambig,
        })
        .0,
        b"\x1b[1;2A"
    );
    assert_eq!(
        KittyKeyEncoded::from(KittyKeyInput {
            key: KittyKey::Delete,
            modifiers: KittyKeyModifiers::NONE,
            event_type: KittyKeyEventType::Repeat,
            flags: disambig_events,
        })
        .0,
        b"\x1b[3;1:2~"
    );
}
