#![cfg(all(feature = "host", feature = "ui"))]
#![allow(non_snake_case)]

use std::cell::RefCell;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::task::{Context, Waker};

use bevy_app::App;
use bevy_ecs::prelude::*;
use dioxus::core::VirtualDom;
use dioxus::prelude::*;
use vmux_ecs::{CollectionView, PagePresented, UiSurface};
use vmux_shortcut::ui::Page;
use vmux_shortcut::{
    BindingView, CatalogSnapshot, Entry, Group, ProbeStatus, RebindTarget, Stroke,
};
use vmux_ui::hooks::UiStateSnapshots;
use vmux_ui::i18n::{CurrentLocale, Locale, translate};
use vmux_ui::page::{PageComponent, PageMount, PageMountConfig, PageMountTarget};
use vmux_ui::surface::Renderer;
use vmux_ui::transport::{BytesListener, HostBinding, PageHost};
use vmux_ui::tui::prelude::*;
use vmux_ui::tui::{CellGrid, EncodedAnsiFrame, Palette, TuiSession, TuiTerminalInput};

fn sample_shortcut_state() -> CatalogSnapshot {
    CatalogSnapshot {
        groups: vec![Group {
            name: "Navigation".to_string(),
            entries: vec![Entry {
                id: "nav.command_palette".to_string(),
                name: "Open Command Palette".to_string(),
                shortcuts: vec![BindingView {
                    label: "⌘K".to_string(),
                    strokes: vec![Stroke {
                        label: "K".to_string(),
                        code: "KeyK".to_string(),
                        ctrl: false,
                        shift: false,
                        alt: false,
                        super_key: true,
                    }],
                    resolves: true,
                    contexts: vec!["global".to_string()],
                    emphasized: true,
                }],
                is_customized: true,
                default_chord: Some("⌘P".to_string()),
                conflicts: Vec::new(),
            }],
        }],
        shortcut_count: 1,
        customized_count: 1,
        conflicts: Vec::new(),
        probe_sequence: Vec::new(),
        probe_status: ProbeStatus::Idle,
        collection_view: CollectionView::List,
        recording_target: None,
    }
}

#[derive(Default)]
struct RecordedShortcutCallbacks {
    reset_all: usize,
    rebind_targets: Vec<Option<String>>,
    probed_codes: Vec<String>,
}

static CALLBACK_LOG: Mutex<Option<Arc<Mutex<RecordedShortcutCallbacks>>>> = Mutex::new(None);

#[component]
fn TestShortcutPage() -> Element {
    let log = CALLBACK_LOG
        .lock()
        .expect("lock callback log")
        .clone()
        .expect("callback log initialized");
    let reset_log = Arc::clone(&log);
    let target_log = Arc::clone(&log);
    let probe_log = Arc::clone(&log);
    rsx! {
        Page {
            state: sample_shortcut_state(),
            on_probe_press: move |stroke: Stroke| {
                probe_log
                    .lock()
                    .expect("lock log")
                    .probed_codes
                    .push(stroke.code);
            },
            on_probe_clear: move |()| {},
            on_collection_view: move |_view: CollectionView| {},
            on_rebind: move |_payload: (String, Vec<Stroke>, Option<String>)| {},
            on_clear: move |_payload: (String, Option<String>)| {},
            on_reset: move |_payload: (String, Option<String>)| {},
            on_reset_all: move |()| {
                reset_log.lock().expect("lock log").reset_all += 1;
            },
            on_rebind_target: move |target: Option<RebindTarget>| {
                target_log
                    .lock()
                    .expect("lock log")
                    .rebind_targets
                    .push(target.map(|item| item.command_id));
            },
        }
    }
}

fn render_html() -> String {
    let listeners: Rc<RefCell<Vec<(String, BytesListener)>>> = Rc::new(RefCell::new(Vec::new()));
    let listen_store = Rc::clone(&listeners);
    let host = HostBinding::from(PageHost {
        listen: Box::new(move |id, listener| {
            listen_store.borrow_mut().push((id.to_string(), listener));
            Ok(())
        }),
        ..PageHost::default()
    });
    let mut dom = VirtualDom::from(PageMountConfig {
        component: TestShortcutPage,
        renderer: Renderer::Html,
        snapshots: UiStateSnapshots::default(),
        host: Some(host),
    });
    dom.rebuild_to_vec();
    for _ in 0..4 {
        let mut ctx = Context::from_waker(Waker::noop());
        let _ = pin!(dom.wait_for_work()).poll(&mut ctx);
        dom.render_immediate_to_vec();
    }
    dioxus_ssr::render(&dom)
}

fn render_tui_text(app: &mut App) -> String {
    let world = app.world_mut();
    let grid = world
        .query_filtered::<&CellGrid, With<TuiSession>>()
        .single(world)
        .expect("tui session grid");
    String::from(grid)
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
fn single_shortcut_page_renders_html_dom_and_interactive_ansi_tui_grid() {
    let _ = CurrentLocale::from(&Locale::from("en-US"));
    let log = Arc::new(Mutex::new(RecordedShortcutCallbacks::default()));
    *CALLBACK_LOG.lock().expect("lock callback log") = Some(Arc::clone(&log));

    let html = render_html();
    assert!(html.contains("Navigation"), "{html}");
    assert!(html.contains("Open Command Palette"), "{html}");
    assert!(html.contains("<kbd"), "{html}");
    assert!(html.contains("⌘K"), "{html}");
    assert!(html.contains(&translate("shortcuts-reset-all")), "{html}");

    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(110, 28).with_palette(Palette::default()));

    app.world_mut().spawn((
        UiSurface::new("about:shortcuts", "Shortcuts", &[]),
        PageMount {
            renderer: Renderer::Tui,
            mounted: false,
        },
        PageMountTarget(TestShortcutPage as PageComponent),
        PagePresented,
    ));

    app.update();
    app.update();

    let tui_text = render_tui_text(&mut app);
    assert!(tui_text.contains("Navigation"), "tui:\n{tui_text}");
    assert!(
        tui_text.contains("Open Command Palette"),
        "tui:\n{tui_text}"
    );
    assert!(tui_text.contains("[⌘K]"), "tui:\n{tui_text}");
    assert!(
        tui_text.contains(&translate("shortcuts-reset-all")),
        "tui:\n{tui_text}"
    );

    let encoded = {
        let world = app.world_mut();
        let frame = world
            .query::<&EncodedAnsiFrame>()
            .single(world)
            .expect("ansi frame");
        String::from_utf8(frame.0.clone()).expect("utf8 ansi")
    };
    assert!(encoded.contains("Open Command Palette"), "ansi:\n{encoded}");

    let (reset_col, reset_row) = find_text_cell(&mut app, &translate("shortcuts-reset-all"));
    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: reset_col,
            row: reset_row,
            modifiers: TuiKeyModifiers::default(),
        }));
    app.update();
    app.update();
    assert_eq!(log.lock().expect("lock log").reset_all, 1);

    let (rebind_col, rebind_row) = find_text_cell(&mut app, &translate("shortcuts-rebind"));
    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: rebind_col,
            row: rebind_row,
            modifiers: TuiKeyModifiers::default(),
        }));
    app.update();
    app.update();
    assert_eq!(
        log.lock().expect("lock log").rebind_targets,
        vec![Some("nav.command_palette".to_string())]
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char(
            'g',
        ))));
    app.update();
    app.update();
    assert_eq!(
        log.lock().expect("lock log").probed_codes,
        vec!["KeyG".to_string()]
    );
}
