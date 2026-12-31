use crate::event::{
    SIDE_SHEET_MAX_WIDTH_PX, SIDE_SHEET_MIN_WIDTH_PX, SideSheetResizeEvent, StackRevealTarget,
};
use dioxus::prelude::dioxus_elements::events::{onpointercancel, onpointermove, onpointerup};
use dioxus::prelude::*;
use vmux_api::bookmark::{
    BookmarkContextMenuRequest, BookmarkDropRequest, BookmarkDropSource, BookmarkDropTarget,
};
use vmux_ui::components::resize::{ColumnResizeHandle, ResizeDragOverlay};
use vmux_ui::hooks::{send, use_ui_selector};
use vmux_ui::i18n::translate;
use vmux_ui::platform::Platform;
use vmux_ui::transport::HostEffect;

use super::bookmark::{BookmarkDragState, BookmarksSection};
use super::state::LayoutUi;
use super::update::UpdateNoticeFooter;
use super::window_drag::WindowDragRegion;
use pane::PaneSection;
use space::SideSheetSpaceCard;

mod pane;
mod space;

#[component]
fn SideSheetGrab(mut resizing: Signal<bool>) -> Element {
    rsx! {
        ColumnResizeHandle {
            active: resizing(),
            class: "group absolute inset-y-0 z-20 flex w-4 cursor-col-resize items-center justify-center".to_string(),
            style: "right:-12px;".to_string(),
            indicator_class: "h-8 w-1 rounded-full bg-foreground/35 opacity-0 transition-[background-color,opacity,transform] duration-150 group-hover:opacity-100".to_string(),
            active_indicator_class: "h-9 w-1 scale-110 rounded-full bg-foreground/45 opacity-100".to_string(),
            on_start: move |_| resizing.set(true),
        }
    }
}

#[component]
pub(super) fn SideSheetView() -> Element {
    let layout = use_context::<LayoutUi>();
    let geometry = use_ui_selector(layout.binding, |ui| ui.layout);
    let Some(state) = geometry() else {
        return rsx! {};
    };
    if !(state.side_sheet_open || state.side_sheet_peek) {
        return rsx! {};
    }

    rsx! { SideSheetContent {} }
}

#[component]
fn SideSheetContent() -> Element {
    let layout = use_context::<LayoutUi>();
    let sheet = use_ui_selector(layout.binding, |ui| {
        (
            ui.layout,
            ui.side_sheet.clone(),
            ui.spaces.clone(),
            ui.bookmarks.clone(),
            ui.bookmark_edit.clone(),
            ui.space_form.clone(),
            ui.active_session.clone(),
            ui.update.clone(),
        )
    });
    let (
        geometry,
        side_sheet,
        spaces,
        bookmarks,
        bookmark_edit,
        space_form,
        active_session,
        update_phase,
    ) = sheet();
    let state = geometry.unwrap_or_default();
    let side_sheet = side_sheet.unwrap_or_default();
    let active_space = side_sheet.active_space;
    let panes = side_sheet.panes;
    let side_sheet_error = (layout.binding.error)();
    let mut settled_reveal = use_signal(|| None::<StackRevealTarget>);
    let reveal_target = use_ui_selector(layout.binding, |ui| {
        (
            ui.layout.unwrap_or_default().side_sheet_open,
            ui.side_sheet.as_ref().and_then(|sheet| sheet.reveal),
        )
    });
    use_effect(move || {
        let (open, target) = reveal_target();
        if !open {
            if settled_reveal().is_some() {
                settled_reveal.set(None);
            }
            return;
        }
        let Some(target) = target else {
            return;
        };
        if settled_reveal().is_some_and(|settled| settled.revision >= target.revision) {
            return;
        }
        let _ = bool::from(HostEffect::ScrollIntoView {
            element: format!("sidesheet-stack-{}-{}", target.pane_id, target.stack_id),
        });
        settled_reveal.set(Some(target));
    });
    let peeking = state.side_sheet_peek && !state.side_sheet_open;
    let host_sheet_width = if peeking {
        state.side_sheet_content_width
    } else {
        state.side_sheet_width
    };
    let sheet_left = if peeking { 0.0 } else { state.window_pad_left };
    let sheet_top = if peeking { 0.0 } else { state.window_pad_top };
    let sheet_bottom = if peeking {
        0.0
    } else {
        state.window_pad_bottom
    };
    let mut sheet_resizing = use_signal(|| false);
    let side_sheet_vars = format!(
        "--vmux-side-sheet-width:{}px;--vmux-side-sheet-left:{}px;--vmux-side-sheet-top:{}px;--vmux-side-sheet-bottom:{}px;--vmux-side-sheet-pad-top:{}px;--vmux-side-sheet-content-width:{}px;",
        host_sheet_width,
        sheet_left,
        sheet_top,
        sheet_bottom,
        crate::event::LayoutGeometry::SPACES_ROW_HEIGHT_PX,
        state.side_sheet_content_width.max(host_sheet_width),
    );
    let aside_class = if peeking {
        "pointer-events-auto fixed left-[var(--vmux-side-sheet-left)] top-[var(--vmux-side-sheet-top)] bottom-[var(--vmux-side-sheet-bottom)] z-30 min-h-0 overflow-visible bg-background/95 shadow-lg backdrop-blur-md w-[var(--vmux-side-sheet-width)]"
    } else {
        "pointer-events-auto fixed left-[var(--vmux-side-sheet-left)] top-[var(--vmux-side-sheet-top)] bottom-[var(--vmux-side-sheet-bottom)] min-h-0 overflow-visible w-[var(--vmux-side-sheet-width)]"
    };
    let active_pane = side_sheet.active_pane;
    let mut drag_state = use_signal(|| None::<BookmarkDragState>);
    use_context_provider(|| drag_state);
    use_drop(move || {
        let _ = send(&BookmarkContextMenuRequest { active: false });
    });
    let drag_listeners: Vec<Attribute> = if drag_state.read().is_none() {
        Vec::new()
    } else {
        vec![
            onpointermove(move |event: Event<PointerData>| {
                let Some(mut drag) = drag_state() else {
                    return;
                };
                let coordinates = event.client_coordinates();
                let dx = coordinates.x - drag.start_x;
                let dy = coordinates.y - drag.start_y;
                if !drag.active && dx * dx + dy * dy < 16.0 {
                    return;
                }
                if !drag.active {
                    let _ = send(&BookmarkContextMenuRequest { active: true });
                }
                drag.current_x = coordinates.x;
                drag.current_y = coordinates.y;
                drag.active = true;
                drag_state.set(Some(drag));
            }),
            onpointerup(move |event: Event<PointerData>| {
                let Some(mut drag) = drag_state() else {
                    return;
                };
                let coordinates = event.client_coordinates();
                let dx = coordinates.x - drag.start_x;
                let dy = coordinates.y - drag.start_y;
                if !drag.active && dx * dx + dy * dy < 16.0 {
                    drag_state.set(None);
                    return;
                }
                event.prevent_default();
                event.stop_propagation();
                drag.active = true;
                let _ = send(&BookmarkContextMenuRequest { active: false });
                if let Some(target) = drag.target.clone() {
                    let _ = send(&BookmarkDropRequest {
                        source: BookmarkDropSource::from(drag.item.clone()),
                        target: BookmarkDropTarget::from(target),
                    });
                }
                drag_state.set(Some(drag));
                spawn(async move {
                    Platform::Sleep(0).await;
                    drag_state.set(None);
                });
            }),
            onpointercancel(move |event: Event<PointerData>| {
                event.prevent_default();
                let _ = send(&BookmarkContextMenuRequest { active: false });
                drag_state.set(None);
            }),
        ]
    };
    rsx! {
        aside {
            id: "vmux-side-sheet",
            class: "{aside_class}",
            style: "{side_sheet_vars}",
            WindowDragRegion {
                id: "side-sheet-titlebar",
                revision: host_sheet_width.to_string(),
                class: "pointer-events-none absolute top-0 h-7",
                style: "left:80px;right:4px;",
            }
            if !peeking {
                SideSheetGrab { resizing: sheet_resizing }
            }
            div { class: "h-full min-h-0 w-full overflow-hidden",
            div { class: "@container flex h-full min-h-0 w-[var(--vmux-side-sheet-content-width)] flex-col pt-[var(--vmux-side-sheet-pad-top)]",
                div {
                    class: "scrollbar-hidden flex min-h-0 flex-1 flex-col overflow-x-hidden overflow-y-auto pb-3 pl-2 pt-2 text-foreground @max-[12rem]:pl-1 @max-[12rem]:pt-1",
                    ..drag_listeners,
                    if let Some(space) = active_space {
                        SideSheetSpaceCard {
                            space,
                            spaces,
                            form: space_form.clone(),
                            active_session,
                        }
                    }
                    if let Some(pane) = active_pane {
                        BookmarksSection {
                            bookmarks: bookmarks.clone(),
                            edit: bookmark_edit.clone(),
                            pane_id: pane.id,
                            expanded: pane.bookmarks_expanded,
                        }
                    }
                    if let Some(err) = side_sheet_error {
                        div { class: "flex shrink-0 items-center px-2 py-1",
                            span { class: "text-ui text-destructive", "{err}" }
                        }
                    } else if panes.is_empty() {
                        div { class: "flex shrink-0 items-center px-2 py-1",
                            span { class: "text-ui text-muted-foreground", {translate("layout-no-stacks")} }
                        }
                    } else {
                        for (i, pane) in panes.iter().enumerate() {
                            PaneSection { key: "{pane.id}", pane: pane.clone(), index: i }
                        }
                    }
                }
                if let Some(phase) = update_phase {
                    UpdateNoticeFooter { phase }
                }
            }
            }
        }
        if sheet_resizing() {
            ResizeDragOverlay {
                origin_x: 0.0,
                origin_width: f64::from(host_sheet_width),
                min_width: f64::from(SIDE_SHEET_MIN_WIDTH_PX),
                max_width: f64::from(SIDE_SHEET_MAX_WIDTH_PX),
                absolute_x: true,
                offset_x: f64::from(sheet_left),
                on_resize: move |width| {
                    let _ = send(&SideSheetResizeEvent {
                        width: width as f32,
                        settled: false,
                    });
                },
                on_commit: move |width| {
                    sheet_resizing.set(false);
                    let _ = send(&SideSheetResizeEvent {
                        width: width as f32,
                        settled: true,
                    });
                },
            }
        }
    }
}

#[cfg(all(test, not(target_os = "ios")))]
mod tests {
    use super::*;
    use crate::event::{SideSheetPane, SideSheetStackActivateRequest, SideSheetState, StackNode};
    use crate::state::{LayoutUiState, LayoutUiStatePatch};
    use dioxus::core::{AttributeValue, ElementId, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};
    use rkyv::rancor;
    use std::{cell::RefCell, collections::HashMap, rc::Rc};
    use tokio::runtime::Builder;
    use vmux_api::{BinEvent, UiStateFrame};
    use vmux_ui::transport::{BytesListener, HostBinding, PageHost};

    #[component]
    fn StackCards() -> Element {
        let layout = LayoutUi::from(());
        use_context_provider(|| layout);
        use_context_provider(|| Signal::new(None::<BookmarkDragState>));
        let panes = use_ui_selector(layout.binding, |state| {
            state.side_sheet.clone().unwrap_or_default().panes
        })();
        rsx! {
            for pane in panes {
                PaneSection { pane, index: 0 }
            }
        }
    }

    #[derive(Default)]
    struct SelectionHost {
        listeners: RefCell<Vec<BytesListener>>,
        requests: RefCell<Vec<u64>>,
    }

    impl SelectionHost {
        fn binding(self: &Rc<Self>) -> HostBinding {
            let send_host = Rc::clone(self);
            let listen_host = Rc::clone(self);
            HostBinding::from(PageHost {
                send: Box::new(move |id, bytes| {
                    if id == SideSheetStackActivateRequest::id() {
                        let request =
                            rkyv::from_bytes::<SideSheetStackActivateRequest, rancor::Error>(bytes)
                                .unwrap();
                        send_host.requests.borrow_mut().push(request.stack_id);
                    }
                    Ok(())
                }),
                listen: Box::new(move |id, listener| {
                    if id == LayoutUiState::id() {
                        listen_host.listeners.borrow_mut().push(listener);
                    }
                    Ok(())
                }),
                ..PageHost::default()
            })
        }
        fn select(&self, active: u64) {
            let mut stacks = Vec::new();
            for id in 1..=3 {
                stacks.push(StackNode {
                    id,
                    agent_id: None,
                    title: format!("Page {id}"),
                    url: "vmux://start/".into(),
                    icon: Default::default(),
                    is_active: id == active,
                    is_loading: false,
                    is_dirty: false,
                    bg_color: None,
                });
            }
            let frame =
                UiStateFrame::<LayoutUiState, LayoutUiStatePatch>::Snapshot(LayoutUiState {
                    side_sheet: Some(SideSheetState {
                        panes: vec![SideSheetPane {
                            id: 10,
                            is_active: true,
                            collapsed: false,
                            bookmarks_expanded: false,
                            any_loading: false,
                            collapsed_stack: None,
                            stacks,
                        }],
                        ..Default::default()
                    }),
                    ..Default::default()
                });
            let bytes = rkyv::to_bytes::<rancor::Error>(&frame).unwrap();
            for listener in &mut *self.listeners.borrow_mut() {
                listener(&bytes);
            }
        }
    }

    struct Cards {
        dom: VirtualDom,
        host: Rc<SelectionHost>,
        rows: HashMap<u64, ElementId>,
    }

    impl Cards {
        fn loaded() -> Self {
            dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
            let host = Rc::new(SelectionHost::default());
            let mut dom = VirtualDom::new(StackCards);
            dom.provide_root_context(host.binding());
            dom.rebuild_in_place();
            dom.render_immediate_to_vec();
            host.select(1);
            let loaded = dom.render_immediate_to_vec();
            dom.render_immediate_to_vec();
            let mut rows = HashMap::new();
            for edit in loaded.edits {
                if let Mutation::SetAttribute {
                    name: "data-vmux-stack-row",
                    value: AttributeValue::Text(value),
                    id,
                    ..
                } = edit
                {
                    rows.insert(value.parse().unwrap(), id);
                }
            }
            assert_eq!(rows.len(), 3);
            Self { dom, host, rows }
        }
        fn click(&mut self, row: u64) {
            self.dom.runtime().handle_event(
                "click",
                Event::new(
                    EventData::Mouse(SerializedMouseData::default()).into_any(),
                    true,
                ),
                self.rows[&row],
            );
            self.dom.render_immediate_to_vec();
        }
        fn selected(&self, expected: u64) {
            let html = dioxus_ssr::render(&self.dom);
            for row in 1..=3 {
                let marker = format!("id=\"sidesheet-stack-10-{row}\"");
                let position = html.find(&marker).unwrap();
                let begin = html.get(..position).unwrap().rfind('<').unwrap();
                let end = position + html.get(position..).unwrap().find('>').unwrap();
                let tag = html.get(begin..end).unwrap();
                let current = if row == expected { "page" } else { "false" };
                assert!(
                    tag.contains(&format!("aria-current=\"{current}\"")),
                    "row {row}, expected selection {expected}: {tag}"
                );
            }
        }
    }

    #[test]
    fn stack_cards_select_before_host_acknowledgement_and_keep_the_latest_click() {
        let runtime = Builder::new_current_thread().enable_time().build().unwrap();
        let _runtime = runtime.enter();
        let mut cards = Cards::loaded();
        cards.click(2);
        cards.selected(2);
        cards.click(3);
        cards.selected(3);
        assert_eq!(*cards.host.requests.borrow(), [2, 3]);
        cards.host.select(2);
        cards.dom.render_immediate_to_vec();
        cards.dom.render_immediate_to_vec();
        cards.selected(3);
        cards.host.select(3);
        cards.dom.render_immediate_to_vec();
        cards.dom.render_immediate_to_vec();
        cards.selected(3);
    }
}
