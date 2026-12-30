#![cfg(feature = "tui")]
#![allow(non_snake_case)]

use std::io::Write;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_api::BinEvent;
use vmux_ecs::{UiEvent, UiPageReady, UiPlugin, UiStateWrite, UiSurface};
use vmux_ui::hooks::{send, use_ui_state};
use vmux_ui::theme::{ThemePreset as UiThemePreset, ThemeScheme, ThemeUiState};
use vmux_ui::tui::prelude::*;
use vmux_ui::tui::{
    Cell, CellGrid, EncodedAnsiFrame, FrameDiffEncoder, HitRegion, HitTest, InputParser, Palette,
    TuiAnimationActive, TuiHitMap, TuiSession, TuiTerminalInput,
};

#[vmux_api::ui_state(Default, Eq)]
struct CounterUiState {
    count: i32,
    label: String,
}

#[vmux_api::ui_event(Eq)]
struct BumpRequest {
    delta: i32,
}

#[vmux_api::ui_event(Eq)]
struct DeniedRequest {
    value: i32,
}

#[derive(Resource, Default)]
struct CounterHost {
    count: i32,
    denied_hits: usize,
}

struct CounterHostPlugin;

impl Plugin for CounterHostPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CounterHost>()
            .add_plugins((
                UiPlugin::<CounterUiState, (BumpRequest, DeniedRequest)>::with_post_update_flush(),
            ))
            .add_observer(on_ready)
            .add_observer(on_bump)
            .add_observer(on_denied);
    }
}

fn on_ready(trigger: On<UiPageReady>, host: Res<CounterHost>, mut commands: Commands) {
    commands.trigger(UiStateWrite::<CounterUiState>::from_event(
        trigger.event().page,
        &CounterUiState {
            count: host.count,
            label: "ready".into(),
        },
    ));
}

fn on_bump(
    trigger: On<UiEvent<BumpRequest>>,
    mut host: ResMut<CounterHost>,
    mut commands: Commands,
) {
    host.count += trigger.event().delta;
    commands.trigger(UiStateWrite::<CounterUiState>::from_event(
        trigger.event().page,
        &CounterUiState {
            count: host.count,
            label: "bumped".into(),
        },
    ));
}

fn on_denied(_: On<UiEvent<DeniedRequest>>, mut host: ResMut<CounterHost>) {
    host.denied_hits += 1;
}

#[component]
fn CounterPage() -> Element {
    let binding = use_ui_state::<CounterUiState>();
    let state = binding.state.read();
    let clicked = use_signal(|| 0u32);
    let mut click_setter = clicked;

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            border: BorderStyle::Single,
            on_key: move |key: TuiKeyEvent| {
                match key.code {
                    TuiKeyCode::Char('+') => {
                        let _ = send(&BumpRequest { delta: 5 });
                    }
                    TuiKeyCode::Char('!') => {
                        let _ = send(&DeniedRequest { value: 1 });
                    }
                    _ => {}
                }
            },
            View {
                direction: Direction::Row,
                column_gap: 1,
                Badge { label: "COUNTER".to_string() }
                Text { text: format!("value={} status={}", state.count, state.label) }
            }
            Rule {}
            View {
                height: Val::Px(2.0),
                focusable: true,
                on_mouse: move |mouse: TuiMouseEvent| {
                    if matches!(mouse.kind, TuiMouseKind::Down(TuiMouseButton::Left)) {
                        click_setter.set(click_setter() + 1);
                    }
                },
                Text { text: format!("clicks={}", clicked()) }
            }
            KeyHint { shortcut: "+".to_string(), label: "add".to_string() }
        }
    }
}

fn render_text(app: &mut App) -> String {
    let world = app.world_mut();
    let grid = world
        .query_filtered::<&CellGrid, With<TuiSession>>()
        .single(world)
        .expect("tui session grid");
    String::from(grid)
}

#[test]
fn page_host_round_trips_ui_state_and_ui_events_with_permissions_and_mouse() {
    let mut app = App::new();
    app.add_plugins((TuiPlugin::headless(44, 8), CounterHostPlugin));
    let surface = UiSurface::new(
        "vmux://counter/",
        "Counter",
        &[CounterUiState::PERMISSION, BumpRequest::PERMISSION],
    );
    app.world_mut().spawn((
        surface,
        (TuiPage::default(), TuiPageMount(CounterPage as fn() -> _)),
    ));

    app.update();
    app.update();
    let initial = render_text(&mut app);
    assert!(initial.contains("COUNTER"), "grid:\n{initial}");
    assert!(initial.contains("value=0 status=ready"), "grid:\n{initial}");

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char(
            '+',
        ))));
    app.update();
    app.update();
    let after_bump = render_text(&mut app);
    assert!(
        after_bump.contains("value=5 status=bumped"),
        "grid:\n{after_bump}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char(
            '!',
        ))));
    app.update();
    app.update();
    assert_eq!(app.world().resource::<CounterHost>().denied_hits, 0);

    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: 2,
            row: 3,
            modifiers: TuiKeyModifiers {
                shift: true,
                ..TuiKeyModifiers::default()
            },
        }));
    app.update();
    assert!(render_text(&mut app).contains("clicks=0"));

    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: 2,
            row: 3,
            modifiers: TuiKeyModifiers::default(),
        }));
    app.update();
    app.update();
    assert!(render_text(&mut app).contains("clicks=1"));

    app.world_mut()
        .write_message(TuiTerminalInput::Resize { cols: 60, rows: 10 });
    app.update();
    let world = app.world_mut();
    let grid = world
        .query_filtered::<&CellGrid, With<TuiSession>>()
        .single(world)
        .unwrap();
    assert_eq!((grid.cols, grid.rows), (60, 10));
}

#[component]
fn InteractiveWidgetsPage() -> Element {
    let mut text = use_signal(|| String::from("hi"));
    let mut submitted = use_signal(String::new);
    let mut modal_open = use_signal(|| false);
    let mut bg_keys = use_signal(|| 0u32);
    let mut scroll = use_signal(|| 0usize);

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            on_key: move |key: TuiKeyEvent| {
                if key.code == TuiKeyCode::Char('m') {
                    modal_open.set(true);
                } else {
                    bg_keys.set(bg_keys() + 1);
                }
            },
            Text { text: "日本語テストABC".to_string(), width: Val::Px(8.0), wrap: TextWrap::Truncate }
            TextInput {
                id: Some("editor".to_string()),
                value: text(),
                focused: !modal_open(),
                on_change: move |event: TextChangeEvent| text.set(event.value),
                on_submit: move |value: String| submitted.set(value),
                on_key: move |key: TuiKeyEvent| {
                    if key.code == TuiKeyCode::Esc {
                        modal_open.set(true);
                    }
                },
            }
            Text { text: format!("sub={} bg={}", submitted(), bg_keys()) }
            VirtualList {
                total: 50,
                viewport_rows: 3,
                scroll_offset: scroll(),
                overscan: 1,
                on_wheel: move |wheel: ScrollWheelEvent| {
                    if wheel.delta_y > 0 {
                        scroll.set((scroll() + 3).min(45));
                    } else {
                        scroll.set(scroll().saturating_sub(3));
                    }
                },
                render_item: Callback::new(move |idx: usize| {
                    rsx! { Text { text: format!("row-{idx:02}") } }
                }),
            }
            MatrixRain {}
            if modal_open() {
                Modal {
                    on_key: move |key: TuiKeyEvent| {
                        if key.code == TuiKeyCode::Esc {
                            modal_open.set(false);
                        }
                    },
                    Text { text: "CONFIRM MODAL".to_string() }
                }
            }
        }
    }
}

#[test]
fn text_input_paste_virtual_list_cjk_truncation_modal_trap_and_matrix_rain() {
    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(36, 12));
    app.world_mut().spawn((
        UiSurface::new("vmux://widgets/", "Widgets", &[]),
        (
            TuiPage::default(),
            TuiPageMount(InteractiveWidgetsPage as fn() -> _),
        ),
    ));
    app.update();
    app.update();

    assert!(
        app.world_mut()
            .query::<&TuiAnimationActive>()
            .single(app.world())
            .unwrap()
            .0
    );
    let initial = render_text(&mut app);
    assert!(initial.contains("日本語 …"), "cjk truncation:\n{initial}");
    assert!(initial.contains("hi"), "text input:\n{initial}");
    assert!(initial.contains("row-00"), "virtual list:\n{initial}");
    assert!(
        !initial.contains("row-40"),
        "virtual list should window:\n{initial}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Paste(" there".into()));
    app.update();
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Enter)));
    app.update();
    app.update();
    let after_submit = render_text(&mut app);
    assert!(
        after_submit.contains("sub=hi there"),
        "grid:\n{after_submit}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Esc)));
    app.update();
    app.update();
    assert!(render_text(&mut app).contains("CONFIRM MODAL"));

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char(
            'x',
        ))));
    app.update();
    app.update();
    assert!(render_text(&mut app).contains("CONFIRM MODAL"));

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Esc)));
    app.update();
    app.update();
    let after_close = render_text(&mut app);
    assert!(!after_close.contains("CONFIRM MODAL"));
    assert!(
        after_close.contains("bg=0"),
        "modal must trap keys away from background:\n{after_close}"
    );
}

#[test]
fn terminal_parser_and_ansi_diff_encoder_handle_kitty_csi_mouse_paste_and_incremental_frames() {
    let mut parser = InputParser::default();
    parser
        .write_all(
            b"\x1b[13;5u\x1b[Z\x1b[A\x1b[<0;5;3M\x1b[<64;5;3M\x1b[200~hello\nworld\x1b[201~\x03",
        )
        .unwrap();
    let parsed: Vec<_> = (&mut parser).collect();
    assert_eq!(parsed.len(), 7);
    assert_eq!(
        parsed[0],
        TuiTerminalInput::Key(TuiKeyEvent::from((
            TuiKeyCode::Enter,
            TuiKeyModifiers {
                ctrl: true,
                ..TuiKeyModifiers::default()
            },
        )))
    );
    assert_eq!(
        parsed[1],
        TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::BackTab))
    );
    assert_eq!(
        parsed[2],
        TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Up))
    );
    assert_eq!(
        parsed[3],
        TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: 4,
            row: 2,
            modifiers: TuiKeyModifiers::default(),
        })
    );
    assert_eq!(
        parsed[4],
        TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::ScrollUp,
            col: 4,
            row: 2,
            modifiers: TuiKeyModifiers::default(),
        })
    );
    assert_eq!(parsed[5], TuiTerminalInput::Paste("hello\nworld".into()));
    assert_eq!(
        parsed[6],
        TuiTerminalInput::Key(TuiKeyEvent::from((
            TuiKeyCode::Char('c'),
            TuiKeyModifiers {
                ctrl: true,
                ..TuiKeyModifiers::default()
            },
        )))
    );

    let mut grid = CellGrid::from((10, 2));
    grid.back.fill(Cell::default());
    grid.cursor = None;
    let style = CellStyle {
        fg: Color::Rgb(120, 200, 140),
        ..CellStyle::default()
    };
    for (col, ch) in "hello".chars().enumerate() {
        let sym = ch.to_string();
        grid.extend([(col as u16, 0, sym.as_str(), 1, style)]);
    }
    let first = Vec::<u8>::from(FrameDiffEncoder {
        profile: ColorProfile::TrueColor,
        grid: &grid,
    });
    let first_str = String::from_utf8(first).unwrap();
    assert!(first_str.starts_with("\x1b[?2026h"));
    assert!(first_str.ends_with("\x1b[?2026l"));
    assert!(first_str.contains("hello"));
    assert!(first_str.contains("38;2;120;200;140"));
    grid.front.clone_from(&grid.back);
    grid.committed_cursor = grid.cursor;
    grid.full_redraw = false;

    let unchanged = Vec::<u8>::from(FrameDiffEncoder {
        profile: ColorProfile::TrueColor,
        grid: &grid,
    });
    assert!(unchanged.is_empty());
}

#[component]
fn CaretAndScrollOverridePage() -> Element {
    let mut text = use_signal(|| String::from("abcdef"));
    let mut caret = use_signal(|| 6usize);
    let mut scroll_y = use_signal(|| 0u16);

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            on_key: move |key: TuiKeyEvent| match key.code {
                TuiKeyCode::Up => {
                    text.set(String::from("日本語"));
                    caret.set("日本語".len());
                }
                TuiKeyCode::Down => {
                    text.set(String::from("日本語"));
                    caret.set(4);
                }
                TuiKeyCode::PageDown => {
                    scroll_y.set(2);
                }
                _ => {}
            },
            TextInput {
                id: Some("caret-input".to_string()),
                value: text(),
                caret: Some(caret()),
                focused: true,
                on_change: move |event: TextChangeEvent| {
                    caret.set(event.caret);
                    text.set(event.value);
                },
            }
            Text { text: format!("val={} caret={}", text(), caret()) }
            ScrollView {
                id: Some("override-scroll".to_string()),
                height: Val::Px(2.0),
                scroll_y: scroll_y(),
                Text { text: "S0".to_string() }
                Text { text: "S1".to_string() }
                Text { text: "S2".to_string() }
                Text { text: "S3".to_string() }
            }
        }
    }
}

#[test]
fn text_input_clears_stale_caret_override_and_snaps_utf8_boundaries() {
    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(40, 8));
    app.world_mut().spawn((
        UiSurface::new("vmux://caret/", "Caret", &[]),
        (
            TuiPage::default(),
            TuiPageMount(CaretAndScrollOverridePage as fn() -> _),
        ),
    ));
    app.update();
    app.update();

    for _ in 0..2 {
        app.world_mut()
            .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Left)));
        app.update();
    }
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Up)));
    app.update();
    app.update();
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char(
            '!',
        ))));
    app.update();
    app.update();
    let after_recall = render_text(&mut app);
    assert!(
        after_recall.contains("val=日本語!"),
        "expected cleared caret_override at end of recalled UTF-8 text:\n{after_recall}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Down)));
    app.update();
    app.update();
    app.world_mut()
        .write_message(TuiTerminalInput::Paste("X".into()));
    app.update();
    app.update();
    let after_mid_paste = render_text(&mut app);
    assert!(
        after_mid_paste.contains("val=日X本語"),
        "expected mid-char caret snapped to char boundary on paste:\n{after_mid_paste}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::ScrollDown,
            col: 1,
            row: 3,
            modifiers: TuiKeyModifiers::default(),
        }));
    app.update();
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(
            TuiKeyCode::PageDown,
        )));
    app.update();
    app.update();
    let after_scroll_prop = render_text(&mut app);
    assert!(
        after_scroll_prop.contains("S2") && !after_scroll_prop.contains("S0"),
        "expected scroll_override cleared when scroll_y prop updated:\n{after_scroll_prop}"
    );
}

#[component]
fn CjkModalPage() -> Element {
    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            Text { text: "日本語テスト".to_string() }
            Modal {
                backdrop: true,
                width: Val::Px(12.0),
                Text { text: "OK".to_string() }
            }
        }
    }
}

#[test]
fn dim_backdrop_preserves_wide_cjk_cells_and_ansi_cursor_tracking() {
    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(30, 10));
    app.world_mut().spawn((
        UiSurface::new("vmux://cjk-modal/", "CjkModal", &[]),
        (TuiPage::default(), TuiPageMount(CjkModalPage as fn() -> _)),
    ));
    app.update();
    app.update();

    let world = app.world_mut();
    let grid = world
        .query_filtered::<&CellGrid, With<TuiSession>>()
        .single(world)
        .unwrap();
    let text = String::from(grid);
    assert!(
        text.contains("日本語テスト"),
        "wide CJK text must survive dim_backdrop:\n{text}"
    );
    let lead = grid.back.first().unwrap();
    let cont = grid.back.get(1).unwrap();
    assert_eq!(lead.symbol, "日");
    assert_eq!(lead.width, 2);
    assert!(lead.style.modifiers.dim);
    assert!(!lead.continuation);
    assert!(cont.continuation);
    let encoded = String::from_utf8(Vec::<u8>::from(FrameDiffEncoder {
        profile: ColorProfile::TrueColor,
        grid,
    }))
    .unwrap();
    assert!(encoded.contains("日本語テスト"), "ansi diff:\n{encoded}");
}

#[component]
fn ScrolledClipPage() -> Element {
    let clicked = use_signal(|| String::from("none"));
    let mut click_top = clicked;
    let mut click_visible = clicked;

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            ScrollView {
                height: Val::Px(4.0),
                scroll_y: 3,
                View {
                    height: Val::Px(1.0),
                    focusable: true,
                    on_mouse: move |_| click_top.set(String::from("row0")),
                    Text { text: "ROW-0".to_string() }
                }
                View {
                    height: Val::Px(1.0),
                    focusable: true,
                    on_mouse: move |_| click_top.set(String::from("row1")),
                    Text { text: "ROW-1".to_string() }
                }
                View {
                    height: Val::Px(4.0),
                    border: BorderStyle::Single,
                    focusable: true,
                    on_mouse: move |_| click_visible.set(String::from("card")),
                    Text { text: "LINE-A\nLINE-B".to_string() }
                }
                View {
                    height: Val::Px(1.0),
                    Text { text: "AFTER".to_string() }
                }
            }
            Text { text: format!("clicked={}", clicked()) }
        }
    }
}

#[test]
fn scroll_view_clips_scrolled_off_children_and_offsets_partial_content() {
    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(24, 6));
    app.world_mut().spawn((
        UiSurface::new("vmux://scroll-clip/", "ScrollClip", &[]),
        (
            TuiPage::default(),
            TuiPageMount(ScrolledClipPage as fn() -> _),
        ),
    ));
    app.update();
    app.update();

    let rendered = render_text(&mut app);
    let lines: Vec<&str> = rendered.lines().collect();
    assert!(
        !rendered.contains("ROW-0"),
        "ROW-0 must be clipped:\n{rendered}"
    );
    assert!(
        !rendered.contains("ROW-1"),
        "ROW-1 must be clipped:\n{rendered}"
    );
    assert!(
        !lines[0].contains('┌'),
        "top border of partially scrolled card must not appear at row 0:\n{rendered}"
    );
    assert!(
        lines[0].contains("LINE-A"),
        "expected LINE-A at row 0:\n{rendered}"
    );
    assert!(
        lines[1].contains("LINE-B"),
        "expected LINE-B at row 1:\n{rendered}"
    );
    assert!(
        lines[2].contains('└'),
        "expected bottom border at row 2:\n{rendered}"
    );
    assert!(
        lines[3].contains("AFTER"),
        "expected AFTER at row 3:\n{rendered}"
    );

    let world = app.world_mut();
    let hits = world
        .query_filtered::<&TuiHitMap, With<TuiSession>>()
        .single(world)
        .unwrap();
    assert!(
        HitRegion::try_from((
            HitTest {
                col: 2,
                row: 0,
                scrollable_only: false,
            },
            hits.regions.as_slice(),
        ))
        .is_ok()
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: 2,
            row: 0,
            modifiers: TuiKeyModifiers::default(),
        }));
    app.update();
    app.update();
    let after_click = render_text(&mut app);
    assert!(
        after_click.contains("clicked=card"),
        "click at row 0 must hit visible card, not scrolled-off ROW-0:\n{after_click}"
    );
}

#[test]
fn input_parser_reassembles_split_sequences_and_modal_blocks_background_paste() {
    let mut parser = InputParser::default();
    let mut feed = |bytes: &[u8]| -> Vec<TuiTerminalInput> {
        parser.write_all(bytes).unwrap();
        (&mut parser).collect()
    };
    assert!(feed(b"\x1b[20").is_empty());
    assert!(feed(b"0~").is_empty());
    assert!(feed(&[0xe6, 0x97]).is_empty());
    assert!(feed(&[0xa5, 0x1b, b'[', b'2', b'0']).is_empty());
    assert_eq!(
        feed(b"1~a"),
        vec![
            TuiTerminalInput::Paste("日".into()),
            TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char('a'))),
        ]
    );

    assert!(feed(b"\x1b").is_empty());
    assert!(feed(b"[").is_empty());
    assert!(feed(b"1;5").is_empty());
    assert_eq!(
        feed(b"A"),
        vec![TuiTerminalInput::Key(TuiKeyEvent::from((
            TuiKeyCode::Up,
            TuiKeyModifiers {
                ctrl: true,
                ..TuiKeyModifiers::default()
            },
        )))]
    );

    assert!(feed(b"\x1bO").is_empty());
    assert_eq!(
        feed(b"P"),
        vec![TuiTerminalInput::Key(TuiKeyEvent::from(
            TuiKeyCode::Function(1)
        ))]
    );

    assert!(feed(&[0xe6]).is_empty());
    assert_eq!(
        feed(&[0x97, 0xa5]),
        vec![TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char(
            '日'
        )))]
    );

    assert!(feed(b"\x1b").is_empty());
    parser.flush().unwrap();
    let flushed: Vec<_> = (&mut parser).collect();
    assert_eq!(
        flushed,
        vec![TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Esc))]
    );

    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(36, 12));
    app.world_mut().spawn((
        UiSurface::new("vmux://modal-paste/", "ModalPaste", &[]),
        (
            TuiPage::default(),
            TuiPageMount(InteractiveWidgetsPage as fn() -> _),
        ),
    ));
    app.update();
    app.update();

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Esc)));
    app.update();
    app.update();
    assert!(render_text(&mut app).contains("CONFIRM MODAL"));

    app.world_mut()
        .write_message(TuiTerminalInput::Paste("INJECTED".into()));
    app.update();
    app.update();

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Esc)));
    app.update();
    app.update();
    let after_close = render_text(&mut app);
    assert!(
        !after_close.contains("INJECTED"),
        "modal must block paste into background TextInput:\n{after_close}"
    );
}

#[component]
fn SubtreeSwapPage() -> Element {
    let mut nested = use_signal(|| true);

    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            on_key: move |key: TuiKeyEvent| {
                if key.code == TuiKeyCode::Char('t') {
                    nested.set(!nested());
                }
            },
            if nested() {
                View {
                    direction: Direction::Column,
                    View {
                        direction: Direction::Column,
                        Text { text: "nested-child".to_string() }
                    }
                }
            } else {
                Text { text: "reused-flat".to_string() }
            }
        }
    }
}

#[test]
fn replacing_nested_subtree_with_flat_subtree_preserves_recycled_entities() {
    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(32, 8));
    app.world_mut().spawn((
        UiSurface::new("vmux://swap/", "Swap", &[]),
        (
            TuiPage::default(),
            TuiPageMount(SubtreeSwapPage as fn() -> _),
        ),
    ));
    app.update();
    app.update();
    assert!(render_text(&mut app).contains("nested-child"));

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char(
            't',
        ))));
    app.update();
    app.update();
    let flat = render_text(&mut app);
    assert!(flat.contains("reused-flat"), "grid:\n{flat}");

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char(
            't',
        ))));
    app.update();
    app.update();
    let nested_again = render_text(&mut app);
    assert!(
        nested_again.contains("nested-child"),
        "grid:\n{nested_again}"
    );
}

#[component]
fn ThemedBannerPage() -> Element {
    let palette = use_tui_palette();
    rsx! {
        View {
            direction: Direction::Column,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            bg: Color::from(palette.bg),
            fg: Color::from(palette.fg),
            Text {
                text: "THEMED".to_string(),
                fg: Color::from(palette.primary),
                bg: Color::from(palette.surface),
            }
        }
    }
}

#[test]
fn tui_dom_renders_without_app_theme_storage() {
    let ui_theme = ThemeUiState {
        preset: UiThemePreset::Ocean,
        scheme: ThemeScheme::Light,
        ..ThemeUiState::default()
    };
    let palette = Palette::from(&ui_theme);

    let mut app = App::new();
    app.add_plugins(TuiDomPlugin::headless(24, 4).with_palette(palette));
    app.world_mut().spawn((
        UiSurface::new("vmux://themed/", "Themed", &[]),
        (
            TuiPage::default(),
            TuiPageMount(ThemedBannerPage as fn() -> _),
        ),
    ));
    app.update();
    app.update();

    let rendered = render_text(&mut app);
    assert!(rendered.contains("THEMED"), "grid:\n{rendered}");

    let world = app.world_mut();
    let (grid, session_palette) = world
        .query_filtered::<(&CellGrid, &TuiThemeRef), With<TuiSession>>()
        .single(world)
        .expect("tui session with palette");
    assert_eq!(session_palette.0, palette);
    let cell = grid.back.first().expect("cell");
    assert_eq!(cell.symbol, "T");
    assert_eq!(cell.style.fg, Color::from(palette.primary));
    assert_eq!(cell.style.bg, Color::from(palette.surface));

    let ansi = String::from_utf8(
        app.world_mut()
            .query::<&EncodedAnsiFrame>()
            .single(app.world())
            .expect("encoded ansi frame")
            .0
            .clone(),
    )
    .expect("utf8 ansi");
    let expected_fg = format!(
        "38;2;{};{};{}",
        palette.primary.0, palette.primary.1, palette.primary.2
    );
    assert!(
        ansi.contains(&expected_fg),
        "expected {expected_fg} in ANSI frame:\n{ansi}"
    );
}
