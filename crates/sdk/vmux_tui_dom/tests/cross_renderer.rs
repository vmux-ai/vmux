#![cfg(feature = "dom")]

use bevy_app::App;
use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_ecs::UiSurface;
use vmux_tui_dom::prelude::*;
use vmux_tui_dom::{
    CellGrid, ColorProfile, EncodedAnsiFrame, FrameDiffEncoder, GridLayout, HitTest, Osc52Sequence,
    Palette, TerminalEnv, TerminalOptions, TuiHitMap, TuiSession, TuiTerminalInput,
};
use vmux_ui::primitives::{
    ActionButton, Column, KeyHint, Row, ScrollBox, SurfaceBadge, SurfaceDivider, SurfaceModal,
    SurfaceText, TextField,
};
use vmux_ui::surface::{
    Renderer, SemanticTone, SurfaceBorder, SurfaceInsets, SurfaceKeyCode, SurfaceKeyEvent,
    SurfaceRole, SurfaceSize, SurfaceTextChange,
};

#[component]
fn SharedWorkspacePage() -> Element {
    let mut count = use_signal(|| 0u32);
    let mut query = use_signal(|| String::from("init"));
    let mut submitted = use_signal(String::new);
    let mut modal_open = use_signal(|| false);
    let mut bg_keys = use_signal(|| 0u32);

    rsx! {
        Column {
            id: Some("root".to_string()),
            width: SurfaceSize::Fill,
            height: SurfaceSize::Fill,
            role: SurfaceRole::Canvas,
            border: SurfaceBorder::Single,
            padding: SurfaceInsets::from((1, 0)),
            on_key: move |key: SurfaceKeyEvent| {
                if key.code == SurfaceKeyCode::Char('m') {
                    modal_open.set(true);
                } else {
                    bg_keys.set(bg_keys() + 1);
                }
            },
            Row {
                gap: 1,
                SurfaceBadge {
                    label: "SHARED".to_string(),
                    tone: SemanticTone::Primary,
                }
                SurfaceText {
                    text: format!("presses={} sub={} bg={}", count(), submitted(), bg_keys()),
                    tone: SemanticTone::Success,
                    bold: true,
                }
            }
            SurfaceDivider {}
            Row {
                gap: 1,
                ActionButton {
                    id: Some("inc-btn".to_string()),
                    label: "Increment".to_string(),
                    tone: SemanticTone::Primary,
                    active: count() > 0,
                    on_press: move |()| count.set(count() + 1),
                }
                ActionButton {
                    id: Some("open-modal-btn".to_string()),
                    label: "Open Modal".to_string(),
                    tone: SemanticTone::Accent,
                    on_press: move |()| modal_open.set(true),
                }
            }
            TextField {
                id: Some("query-input".to_string()),
                value: query(),
                placeholder: "Type query...".to_string(),
                focused: false,
                on_change: move |change: SurfaceTextChange| query.set(change.value),
                on_submit: move |value: String| submitted.set(value),
            }
            ScrollBox {
                height: SurfaceSize::Cells(2),
                SurfaceText { text: "ScrollItem-0".to_string(), tone: SemanticTone::Info }
                SurfaceText { text: "ScrollItem-1".to_string(), tone: SemanticTone::Muted }
            }
            KeyHint {
                shortcut: "Enter".to_string(),
                label: "activate".to_string(),
            }
            if modal_open() {
                SurfaceModal {
                    id: Some("confirm-modal".to_string()),
                    backdrop: true,
                    on_key: move |key: SurfaceKeyEvent| {
                        if key.code == SurfaceKeyCode::Escape {
                            modal_open.set(false);
                        }
                    },
                    SurfaceText {
                        text: "MODAL DIALOG OPEN".to_string(),
                        tone: SemanticTone::Warning,
                        bold: true,
                    }
                    ActionButton {
                        id: Some("modal-close-btn".to_string()),
                        label: "Dismiss".to_string(),
                        tone: SemanticTone::Destructive,
                        on_press: move |()| modal_open.set(false),
                    }
                }
            }
        }
    }
}

fn render_tui_text(app: &mut App) -> String {
    let world = app.world_mut();
    let grid = world
        .query_filtered::<&CellGrid, With<TuiSession>>()
        .single(world)
        .expect("tui session grid");
    GridLayout::for_grid(grid).plain_text(grid)
}

fn find_text_cell(app: &mut App, needle: &str) -> (u16, u16) {
    let text = render_tui_text(app);
    for (row, line) in text.lines().enumerate() {
        if let Some(col) = line.find(needle) {
            return (col as u16, row as u16);
        }
    }
    panic!("failed to locate {needle:?} in grid:\n{text}");
}

#[test]
fn same_shared_component_renders_to_html_dom_and_interactive_tui_cell_grid() {
    let mut ssr_dom = VirtualDom::new(SharedWorkspacePage);
    ssr_dom.provide_root_context(Renderer::Html);
    ssr_dom.rebuild_in_place();
    let html = dioxus_ssr::render(&ssr_dom);
    assert!(html.contains("SHARED"), "html:\n{html}");
    assert!(html.contains("presses=0 sub= bg=0"), "html:\n{html}");
    assert!(html.contains("<button"), "html:\n{html}");
    assert!(html.contains("Increment"), "html:\n{html}");
    assert!(html.contains("<input"), "html:\n{html}");
    assert!(html.contains("value=\"init\""), "html:\n{html}");
    assert!(html.contains("role=\"separator\""), "html:\n{html}");
    assert!(html.contains("<kbd"), "html:\n{html}");
    assert!(html.contains("ScrollItem-0"), "html:\n{html}");

    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(80, 24).with_palette(Palette::default()));
    app.world_mut().spawn((
        UiSurface::new("vmux://shared-demo/", "Shared", &[]),
        TuiPage::new(SharedWorkspacePage),
    ));
    app.update();
    app.update();

    let initial = render_tui_text(&mut app);
    assert!(initial.contains("SHARED"), "tui:\n{initial}");
    assert!(initial.contains("presses=0 sub= bg=0"), "tui:\n{initial}");
    assert!(initial.contains("Increment"), "tui:\n{initial}");
    assert!(initial.contains("init"), "tui:\n{initial}");
    assert!(initial.contains("ScrollItem-0"), "tui:\n{initial}");
    assert!(initial.contains("[Enter]"), "tui:\n{initial}");
    assert!(initial.contains('─'), "divider missing:\n{initial}");

    let (btn_col, btn_row) = find_text_cell(&mut app, "Increment");
    let hit_exists = {
        let world = app.world_mut();
        let hits = world
            .query_filtered::<&TuiHitMap, With<TuiSession>>()
            .single(world)
            .expect("hit map");
        (HitTest {
            col: btn_col,
            row: btn_row,
            scrollable_only: false,
        })
        .find(&hits.regions)
        .is_some()
    };
    assert!(hit_exists, "Increment button must be in TuiHitMap");

    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: btn_col,
            row: btn_row,
            modifiers: TuiKeyModifiers::default(),
        }));
    app.update();
    app.update();
    let after_click = render_tui_text(&mut app);
    assert!(
        after_click.contains("presses=1"),
        "click must press ActionButton:\n{after_click}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Enter)));
    app.update();
    app.update();
    let after_enter = render_tui_text(&mut app);
    assert!(
        after_enter.contains("presses=2"),
        "Enter on focused ActionButton must press it:\n{after_enter}"
    );

    let (input_col, input_row) = find_text_cell(&mut app, "init");
    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: input_col,
            row: input_row,
            modifiers: TuiKeyModifiers::default(),
        }));
    app.update();
    for ch in ['!', 'o', 'k'] {
        app.world_mut()
            .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
                ch,
            ))));
        app.update();
    }
    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Enter)));
    app.update();
    app.update();
    let after_submit = render_tui_text(&mut app);
    assert!(
        after_submit.contains("sub=init!ok"),
        "TextField input + submit must round-trip:\n{after_submit}"
    );

    let (modal_btn_col, modal_btn_row) = find_text_cell(&mut app, "Open Modal");
    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: modal_btn_col,
            row: modal_btn_row,
            modifiers: TuiKeyModifiers::default(),
        }));
    app.update();
    app.update();
    let with_modal = render_tui_text(&mut app);
    assert!(
        with_modal.contains("MODAL DIALOG OPEN"),
        "SurfaceModal must open:\n{with_modal}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            'z',
        ))));
    app.update();
    app.update();
    let trapped = render_tui_text(&mut app);
    assert!(
        trapped.contains("MODAL DIALOG OPEN") && trapped.contains("bg=0"),
        "SurfaceModal must trap keys away from background:\n{trapped}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Esc)));
    app.update();
    app.update();
    let after_close = render_tui_text(&mut app);
    assert!(
        !after_close.contains("MODAL DIALOG OPEN"),
        "Escape must close SurfaceModal:\n{after_close}"
    );
    assert!(
        after_close.contains("bg=0"),
        "closing modal must not leak keys to background:\n{after_close}"
    );
}

#[test]
fn color_profiles_encode_truecolor_ansi256_ansi16_and_monochrome_accurately() {
    let mut app = App::new();
    app.add_plugins(
        TuiPlugin::headless(80, 24)
            .with_palette(Palette::default())
            .with_color_profile(ColorProfile::TrueColor),
    );
    app.world_mut().spawn((
        UiSurface::new("vmux://profiles/", "Profiles", &[]),
        TuiPage::new(SharedWorkspacePage),
    ));
    app.update();
    app.update();

    let encoded_live = {
        let world = app.world_mut();
        let frame = world
            .query::<&EncodedAnsiFrame>()
            .single(world)
            .expect("encoded frame");
        String::from_utf8(frame.0.clone()).expect("utf8")
    };
    assert!(
        encoded_live.contains("38;2;"),
        "live TrueColor SGR:\n{encoded_live}"
    );

    let grid = {
        let world = app.world_mut();
        let grid = world
            .query_filtered::<&CellGrid, With<TuiSession>>()
            .single(world)
            .expect("grid");
        grid.clone()
    };

    let truecolor = String::from_utf8(Vec::<u8>::from(FrameDiffEncoder {
        profile: ColorProfile::TrueColor,
        grid: &grid,
    }))
    .expect("utf8");
    assert!(
        truecolor.contains("38;2;"),
        "TrueColor must emit 24-bit SGR"
    );
    assert!(truecolor.contains("SHARED"));

    let ansi256 = String::from_utf8(Vec::<u8>::from(FrameDiffEncoder {
        profile: ColorProfile::Ansi256,
        grid: &grid,
    }))
    .expect("utf8");
    assert!(ansi256.contains("38;5;"), "Ansi256 must emit 256-color SGR");
    assert!(
        !ansi256.contains("38;2;") && !ansi256.contains("48;2;"),
        "Ansi256 must never emit 24-bit SGR"
    );

    let ansi16 = String::from_utf8(Vec::<u8>::from(FrameDiffEncoder {
        profile: ColorProfile::Ansi16,
        grid: &grid,
    }))
    .expect("utf8");
    assert!(
        !ansi16.contains("38;2;")
            && !ansi16.contains("48;2;")
            && !ansi16.contains("38;5;")
            && !ansi16.contains("48;5;"),
        "Ansi16 must never emit 24-bit or 256-color SGR"
    );
    assert!(ansi16.contains("SHARED"));

    let monochrome = String::from_utf8(Vec::<u8>::from(FrameDiffEncoder {
        profile: ColorProfile::Monochrome,
        grid: &grid,
    }))
    .expect("utf8");
    assert!(
        !monochrome.contains("38;")
            && !monochrome.contains("48;")
            && !monochrome.contains(";30")
            && !monochrome.contains(";31")
            && !monochrome.contains(";32")
            && !monochrome.contains(";33")
            && !monochrome.contains(";34")
            && !monochrome.contains(";35")
            && !monochrome.contains(";36")
            && !monochrome.contains(";37")
            && !monochrome.contains(";40")
            && !monochrome.contains(";41")
            && !monochrome.contains(";42")
            && !monochrome.contains(";43")
            && !monochrome.contains(";44")
            && !monochrome.contains(";45")
            && !monochrome.contains(";46")
            && !monochrome.contains(";47")
            && !monochrome.contains(";90")
            && !monochrome.contains(";91")
            && !monochrome.contains(";92")
            && !monochrome.contains(";93")
            && !monochrome.contains(";94")
            && !monochrome.contains(";95")
            && !monochrome.contains(";96")
            && !monochrome.contains(";97"),
        "Monochrome must not emit ANSI color codes:\n{monochrome}"
    );
    assert!(monochrome.contains("SHARED"));
}

#[test]
fn terminal_compatibility_detection_guards_legacy_terminals_and_no_color() {
    assert_eq!(ColorProfile::detect(), ColorProfile::Ansi16);
    assert_eq!(
        ColorProfile::from_env(None, Some("xterm")),
        ColorProfile::Ansi16
    );
    assert_eq!(
        ColorProfile::from_env(None, Some("vt100")),
        ColorProfile::Ansi16
    );
    assert_eq!(
        ColorProfile::from_env(None, Some("dumb")),
        ColorProfile::Monochrome
    );
    assert_eq!(
        ColorProfile::from_env(None, Some("xterm-256color")),
        ColorProfile::Ansi256
    );
    assert_eq!(
        ColorProfile::from_env(Some("truecolor"), Some("xterm-256color")),
        ColorProfile::TrueColor
    );

    let no_color = TerminalEnv {
        colorterm: Some("truecolor".to_string()),
        term: Some("xterm-kitty".to_string()),
        no_color: true,
        ..TerminalEnv::default()
    };
    assert_eq!(ColorProfile::from(&no_color), ColorProfile::Monochrome);

    let apple_terminal = TerminalEnv {
        term: Some("xterm-256color".to_string()),
        term_program: Some("Apple_Terminal".to_string()),
        ..TerminalEnv::default()
    };
    let apple_opts = TerminalOptions::from(&apple_terminal);
    assert_eq!(apple_opts.color_profile, ColorProfile::Ansi256);
    assert!(!apple_opts.kitty_keyboard);

    let screen = TerminalEnv {
        term: Some("screen-256color".to_string()),
        ..TerminalEnv::default()
    };
    assert!(!TerminalOptions::from(&screen).kitty_keyboard);

    let ghostty = TerminalEnv {
        term: Some("xterm-ghostty".to_string()),
        term_program: Some("ghostty".to_string()),
        tmux: true,
        ..TerminalEnv::default()
    };
    let ghostty_opts = TerminalOptions::from(&ghostty);
    assert_eq!(ghostty_opts.color_profile, ColorProfile::TrueColor);
    assert!(ghostty_opts.kitty_keyboard);
    assert!(ghostty_opts.tmux);

    assert_eq!(
        Osc52Sequence::from(("copied", ghostty_opts.tmux)).0,
        "\x1bPtmux;\x1b\x1b]52;c;Y29waWVk\x07\x1b\\"
    );
}
