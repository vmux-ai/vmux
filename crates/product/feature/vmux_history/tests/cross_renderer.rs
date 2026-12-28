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
use vmux_ecs::{PagePresented, UiEvent, UiIpcEventPlugin, UiStatePlugin, UiStateWrite, UiSurface};
use vmux_history::event::{
    HistoryClearAllRequest, HistoryClearConfirmRequest, HistoryDeleteRequest, HistoryEntry,
    HistoryOpenRequest, HistoryQueryRequest, HistorySelectRequest,
};
use vmux_history::state::HistoryUiState;
use vmux_history::ui::Page;
use vmux_ui::hooks::UiStateSnapshots;
use vmux_ui::i18n::{Locale, translate};
use vmux_ui::page::{PageMountConfig, UiPagePlugin};
use vmux_ui::surface::Renderer;
use vmux_ui::transport::{BytesListener, HostBinding, PageHost};
use vmux_ui::tui::prelude::*;
use vmux_ui::tui::{CellGrid, EncodedAnsiFrame, GridLayout, Palette, TuiSession, TuiTerminalInput};

fn sample_history_state(clear_confirm_open: bool) -> HistoryUiState {
    let now = 30 * 86_400_000 + 3_600_000;
    HistoryUiState {
        entries: vec![
            HistoryEntry {
                url_entity_bits: 101,
                url: "https://docs.rs/bevy_ecs".to_string(),
                title: "Bevy ECS Docs".to_string(),
                favicon_url: String::new(),
                visit_created_at: now - 1_000,
                visit_count: 4,
                last_visited_at: now - 1_000,
            },
            HistoryEntry {
                url_entity_bits: 202,
                url: "https://vmux.ai/features".to_string(),
                title: "Vmux Features".to_string(),
                favicon_url: String::new(),
                visit_created_at: now - 2_000,
                visit_count: 2,
                last_visited_at: now - 2_000,
            },
        ],
        total_count: 2,
        has_more: false,
        loading_more: false,
        query: String::new(),
        selected_url_bits: Some(101),
        clear_confirm_open,
    }
}

fn render_html_with_state(state: HistoryUiState) -> String {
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
        UiStateFrame::<HistoryUiState, <HistoryUiState as UiState>::Update>::Snapshot(state);
    let bytes = rkyv::to_bytes::<RkyvError>(&frame).expect("serialize history state");
    for (id, listener) in listeners.borrow_mut().iter_mut() {
        if id == HistoryUiState::id() {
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
struct RecordedHistoryEvents {
    opened: Vec<String>,
    selected: Vec<Option<u64>>,
    deleted: Vec<u64>,
    clear_confirm: Vec<bool>,
    cleared: usize,
    queries: Vec<String>,
}

#[test]
fn single_history_page_renders_html_dom_and_interactive_ansi_tui_grid() {
    Locale::from("en-US").make_current();

    let html = render_html_with_state(sample_history_state(false));
    assert!(html.contains("data-vmux-collection-toolbar"), "{html}");
    assert!(html.contains("role=\"toolbar\""), "{html}");
    assert!(html.contains("data-vmux-virtual-list"), "{html}");
    assert!(html.contains("Bevy ECS Docs"), "{html}");
    assert!(html.contains("https://docs.rs/bevy_ecs"), "{html}");
    assert!(html.contains("Vmux Features"), "{html}");
    assert!(html.contains(&translate("history-clear-all")), "{html}");

    let html_with_dialog = render_html_with_state(sample_history_state(true));
    assert!(
        html_with_dialog.contains("role=\"alertdialog\""),
        "{html_with_dialog}"
    );
    assert!(
        html_with_dialog.contains(&translate("history-clear-confirm")),
        "{html_with_dialog}"
    );

    let mut app = App::new();
    app.init_resource::<RecordedHistoryEvents>();
    app.add_plugins((
        TuiPlugin::headless(110, 28).with_palette(Palette::default()),
        UiPagePlugin::page("vmux://history/", "History", Page),
        UiStatePlugin::<HistoryUiState>::default(),
        UiIpcEventPlugin::<(
            HistoryOpenRequest,
            HistorySelectRequest,
            HistoryDeleteRequest,
            HistoryClearConfirmRequest,
            HistoryClearAllRequest,
            HistoryQueryRequest,
        )>::default(),
    ));
    app.add_observer(
        |trigger: On<UiEvent<HistoryOpenRequest>>, mut log: ResMut<RecordedHistoryEvents>| {
            log.opened.push(trigger.event().payload.url.clone());
        },
    )
    .add_observer(
        |trigger: On<UiEvent<HistorySelectRequest>>, mut log: ResMut<RecordedHistoryEvents>| {
            log.selected.push(trigger.event().payload.url_entity_bits);
        },
    )
    .add_observer(
        |trigger: On<UiEvent<HistoryDeleteRequest>>, mut log: ResMut<RecordedHistoryEvents>| {
            log.deleted.push(trigger.event().payload.url_entity_bits);
        },
    )
    .add_observer(
        |trigger: On<UiEvent<HistoryClearConfirmRequest>>,
         mut log: ResMut<RecordedHistoryEvents>| {
            log.clear_confirm.push(trigger.event().payload.open);
        },
    )
    .add_observer(
        |_trigger: On<UiEvent<HistoryClearAllRequest>>, mut log: ResMut<RecordedHistoryEvents>| {
            log.cleared += 1;
        },
    )
    .add_observer(
        |trigger: On<UiEvent<HistoryQueryRequest>>, mut log: ResMut<RecordedHistoryEvents>| {
            log.queries.push(trigger.event().payload.query.clone());
        },
    );

    let page = app
        .world_mut()
        .spawn((
            UiSurface::new(
                "vmux://history/",
                "History",
                &[
                    HistoryUiState::PERMISSION,
                    HistoryOpenRequest::PERMISSION,
                    HistorySelectRequest::PERMISSION,
                    HistoryDeleteRequest::PERMISSION,
                    HistoryClearConfirmRequest::PERMISSION,
                    HistoryClearAllRequest::PERMISSION,
                    HistoryQueryRequest::PERMISSION,
                ],
            ),
            PagePresented,
            vmux_ecs::UiState::<HistoryUiState>::default(),
        ))
        .id();

    app.update();
    app.update();

    app.world_mut()
        .trigger(UiStateWrite::<HistoryUiState>::from_event(
            page,
            &sample_history_state(false),
        ));
    app.update();
    app.update();

    let tui_text = render_tui_text(&mut app);
    assert!(tui_text.contains("Bevy ECS Docs"), "tui:\n{tui_text}");
    assert!(tui_text.contains("Vmux Features"), "tui:\n{tui_text}");
    assert!(
        tui_text.contains(&translate("history-clear-all")),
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
    assert!(encoded.contains("Bevy ECS Docs"), "ansi:\n{encoded}");

    let (entry_col, entry_row) = find_text_cell(&mut app, "Bevy ECS Docs");
    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: entry_col,
            row: entry_row,
            modifiers: TuiKeyModifiers::default(),
        }));
    app.update();
    app.update();
    assert_eq!(
        app.world().resource::<RecordedHistoryEvents>().opened,
        vec!["https://docs.rs/bevy_ecs".to_string()]
    );
    assert_eq!(
        app.world().resource::<RecordedHistoryEvents>().selected,
        vec![Some(101)]
    );

    let (clear_col, clear_row) = find_text_cell(&mut app, &translate("history-clear-all"));
    app.world_mut()
        .write_message(TuiTerminalInput::Mouse(TuiMouseEvent {
            kind: TuiMouseKind::Down(TuiMouseButton::Left),
            col: clear_col,
            row: clear_row,
            modifiers: TuiKeyModifiers::default(),
        }));
    app.update();
    app.update();
    assert_eq!(
        app.world()
            .resource::<RecordedHistoryEvents>()
            .clear_confirm,
        vec![true]
    );

    app.world_mut()
        .trigger(UiStateWrite::<HistoryUiState>::from_event(
            page,
            &sample_history_state(true),
        ));
    app.update();
    app.update();
    let modal_text = render_tui_text(&mut app);
    assert!(
        modal_text.contains(&translate("history-clear-confirm")),
        "confirm modal missing:\n{modal_text}"
    );

    app.world_mut()
        .write_message(TuiTerminalInput::Key(TuiKeyEvent::new(TuiKeyCode::Esc)));
    app.update();
    app.update();
    assert_eq!(
        app.world()
            .resource::<RecordedHistoryEvents>()
            .clear_confirm,
        vec![true, false]
    );
}
