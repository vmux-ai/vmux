#![allow(non_snake_case)]

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_api::BinEvent;
use vmux_ecs::{UiIpcEventPlugin, UiIpcInput, UiPageReady, UiStatePlugin, UiStateWrite, UiSurface};
use vmux_tui_dom::prelude::*;
use vmux_tui_dom::{
    CellGrid, InputParser, TuiAnimationActive, TuiSession, TuiTerminalInput, encode_frame_diff,
};
use vmux_ui::hooks::{send, use_ui_state};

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
                UiStatePlugin::<CounterUiState>::with_post_update_flush(),
                UiIpcEventPlugin::<(BumpRequest, DeniedRequest)>::default(),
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
    trigger: On<UiIpcInput<BumpRequest>>,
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

fn on_denied(_: On<UiIpcInput<DeniedRequest>>, mut host: ResMut<CounterHost>) {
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
            direction: FlexDirection::Column,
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
                direction: FlexDirection::Row,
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
    world
        .query_filtered::<&CellGrid, With<TuiSession>>()
        .single(world)
        .expect("tui session grid")
        .plain_text()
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
    app.world_mut().spawn((surface, TuiPage::new(CounterPage)));

    app.update();
    app.update();
    let initial = render_text(&mut app);
    assert!(initial.contains("COUNTER"), "grid:\n{initial}");
    assert!(initial.contains("value=0 status=ready"), "grid:\n{initial}");

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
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
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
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
    assert_eq!((grid.cols(), grid.rows()), (60, 10));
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
            direction: FlexDirection::Column,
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
        TuiPage::new(InteractiveWidgetsPage),
    ));
    app.update();
    app.update();

    assert!(app.world().resource::<TuiAnimationActive>().0);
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
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Enter)));
    app.update();
    app.update();
    let after_submit = render_text(&mut app);
    assert!(
        after_submit.contains("sub=hi there"),
        "grid:\n{after_submit}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Esc)));
    app.update();
    app.update();
    assert!(render_text(&mut app).contains("CONFIRM MODAL"));

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            'x',
        ))));
    app.update();
    app.update();
    assert!(render_text(&mut app).contains("CONFIRM MODAL"));

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Esc)));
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
    let parsed = parser
        .feed(b"\x1b[13;5u\x1b[Z\x1b[A\x1b[<0;5;3M\x1b[<64;5;3M\x1b[200~hello\nworld\x1b[201~\x03");
    assert_eq!(parsed.len(), 7);
    assert_eq!(
        parsed[0],
        TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
            TuiKeyCode::Enter,
            TuiKeyModifiers {
                ctrl: true,
                ..TuiKeyModifiers::default()
            },
        ))
    );
    assert_eq!(
        parsed[1],
        TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::BackTab))
    );
    assert_eq!(
        parsed[2],
        TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Up))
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
        TuiTerminalInput::Key(TuiKeyEvent::with_modifiers(
            TuiKeyCode::Char('c'),
            TuiKeyModifiers {
                ctrl: true,
                ..TuiKeyModifiers::default()
            },
        ))
    );

    let mut grid = CellGrid::new(10, 2);
    grid.begin_frame();
    grid.draw_text(
        grid.bounds(),
        grid.bounds(),
        "hello",
        CellStyle {
            fg: Color::Rgb(120, 200, 140),
            ..CellStyle::default()
        },
        TextWrap::None,
    );
    let first = encode_frame_diff(&grid, ColorProfile::TrueColor);
    let first_str = String::from_utf8(first).unwrap();
    assert!(first_str.starts_with("\x1b[?2026h"));
    assert!(first_str.ends_with("\x1b[?2026l"));
    assert!(first_str.contains("hello"));
    assert!(first_str.contains("38;2;120;200;140"));
    grid.commit();

    let unchanged = encode_frame_diff(&grid, ColorProfile::TrueColor);
    assert!(unchanged.is_empty());
}
