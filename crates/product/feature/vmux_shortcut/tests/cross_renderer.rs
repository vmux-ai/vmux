#![cfg(feature = "host")]

use std::cell::RefCell;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Waker};

use bevy_app::App;
use bevy_ecs::prelude::*;
use dioxus::core::VirtualDom;
use rkyv::rancor::Error as RkyvError;
use vmux_api::{BinEvent, UiState, UiStateFrame};
use vmux_ecs::{
    CollectionView, PagePresented, UiEvent, UiIpcEventPlugin, UiStatePlugin, UiStateWrite,
    UiSurface,
};
use vmux_shortcut::ui::Page;
use vmux_shortcut::{
    ResetAllShortcutsRequest, ShortcutBinding, ShortcutEntry, ShortcutGroup,
    ShortcutProbePressRequest, ShortcutProbeStatus, ShortcutRebindTargetRequest, ShortcutStroke,
    ShortcutUiState,
};
use vmux_ui::hooks::UiStateSnapshots;
use vmux_ui::i18n::{Locale, translate};
use vmux_ui::page::{PageComponent, PageMount, PageMountConfig, PageMountTarget};
use vmux_ui::surface::Renderer;
use vmux_ui::transport::{BytesListener, HostBinding, PageHost};
use vmux_ui::tui::prelude::*;
use vmux_ui::tui::{CellGrid, EncodedAnsiFrame, GridLayout, Palette, TuiSession, TuiTerminalInput};

fn sample_shortcut_state() -> ShortcutUiState {
    ShortcutUiState {
        groups: vec![ShortcutGroup {
            name: "Navigation".to_string(),
            entries: vec![ShortcutEntry {
                id: "nav.command_palette".to_string(),
                name: "Open Command Palette".to_string(),
                shortcuts: vec![ShortcutBinding {
                    label: "⌘K".to_string(),
                    strokes: vec![ShortcutStroke {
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
        probe_status: ShortcutProbeStatus::Idle,
        collection_view: CollectionView::List,
        recording_target: None,
    }
}

fn render_html_with_state(state: ShortcutUiState) -> String {
    let listeners: Rc<RefCell<Vec<(String, BytesListener)>>> = Rc::new(RefCell::new(Vec::new()));
    let listen_store = Rc::clone(&listeners);
    let host = HostBinding::new(PageHost {
        listen: Box::new(move |id, listener| {
            listen_store.borrow_mut().push((id.to_string(), listener));
            Ok(())
        }),
        ..PageHost::default()
    });
    let mut dom = VirtualDom::from(PageMountConfig {
        component: Page,
        renderer: Renderer::Html,
        snapshots: UiStateSnapshots::default(),
        host: Some(host),
    });
    dom.rebuild_to_vec();
    let mut context = Context::from_waker(Waker::noop());
    let _ = pin!(dom.wait_for_work()).poll(&mut context);
    dom.render_immediate_to_vec();

    let frame =
        UiStateFrame::<ShortcutUiState, <ShortcutUiState as UiState>::Update>::Snapshot(state);
    let bytes = rkyv::to_bytes::<RkyvError>(&frame).expect("serialize shortcut state");
    for (id, listener) in listeners.borrow_mut().iter_mut() {
        if id == ShortcutUiState::id() {
            listener(&bytes);
        }
    }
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

#[derive(Resource, Default)]
struct RecordedShortcutEvents {
    reset_all: usize,
    rebind_targets: Vec<Option<String>>,
    probed_codes: Vec<String>,
}

#[test]
fn single_shortcut_page_renders_html_dom_and_interactive_ansi_tui_grid() {
    Locale::from("en-US").make_current();

    let html = render_html_with_state(sample_shortcut_state());
    assert!(html.contains("Navigation"), "{html}");
    assert!(html.contains("Open Command Palette"), "{html}");
    assert!(html.contains("<kbd"), "{html}");
    assert!(html.contains("⌘K"), "{html}");
    assert!(html.contains(&translate("shortcuts-reset-all")), "{html}");

    let mut app = App::new();
    app.init_resource::<RecordedShortcutEvents>();
    app.add_plugins((
        TuiPlugin::headless(110, 28).with_palette(Palette::default()),
        UiStatePlugin::<ShortcutUiState>::default(),
        UiIpcEventPlugin::<(
            ResetAllShortcutsRequest,
            ShortcutRebindTargetRequest,
            ShortcutProbePressRequest,
        )>::default(),
    ));
    app.add_observer(
        |_trigger: On<UiEvent<ResetAllShortcutsRequest>>,
         mut log: ResMut<RecordedShortcutEvents>| {
            log.reset_all += 1;
        },
    )
    .add_observer(
        |trigger: On<UiEvent<ShortcutRebindTargetRequest>>,
         mut log: ResMut<RecordedShortcutEvents>| {
            log.rebind_targets.push(
                trigger
                    .event()
                    .payload
                    .target
                    .as_ref()
                    .map(|target| target.command_id.clone()),
            );
        },
    )
    .add_observer(
        |trigger: On<UiEvent<ShortcutProbePressRequest>>,
         mut log: ResMut<RecordedShortcutEvents>| {
            log.probed_codes
                .push(trigger.event().payload.stroke.code.clone());
        },
    );

    let page = app
        .world_mut()
        .spawn((
            UiSurface::new(
                "vmux://shortcuts/",
                "Shortcuts",
                &[
                    ShortcutUiState::PERMISSION,
                    ResetAllShortcutsRequest::PERMISSION,
                    ShortcutRebindTargetRequest::PERMISSION,
                    ShortcutProbePressRequest::PERMISSION,
                ],
            ),
            PageMount {
                renderer: Renderer::Tui,
                mounted: false,
            },
            PageMountTarget(Page as PageComponent),
            PagePresented,
            vmux_ecs::UiState::<ShortcutUiState>::default(),
        ))
        .id();

    app.update();
    app.update();

    app.world_mut()
        .trigger(UiStateWrite::<ShortcutUiState>::from_event(
            page,
            &sample_shortcut_state(),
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
    assert_eq!(
        app.world().resource::<RecordedShortcutEvents>().reset_all,
        1
    );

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
        app.world()
            .resource::<RecordedShortcutEvents>()
            .rebind_targets,
        vec![Some("nav.command_palette".to_string())]
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Char(
            'g',
        ))));
    app.update();
    app.update();
    assert_eq!(
        app.world()
            .resource::<RecordedShortcutEvents>()
            .probed_codes,
        vec!["KeyG".to_string()]
    );
}
