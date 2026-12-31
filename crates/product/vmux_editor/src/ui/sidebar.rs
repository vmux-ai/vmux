use crate::{EXPLORER_MAX_WIDTH, EXPLORER_MIN_WIDTH};
use dioxus::prelude::*;
use vmux_contract::event::{
    ExplorerPanelSetVisible, ExplorerPanelViewportWidth, ExplorerPanelWidth,
};
use vmux_ui::components::page::PageSidebarToggle;
use vmux_ui::components::resize::{ColumnResizeHandle, ResizeDragOverlay};
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::{KeyClaimed, send};
use vmux_ui::i18n::translate;
use vmux_ui::motion::Motion;

use super::explorer::{ExplorerPanel, SidebarView};
use super::key::FileKeys;
use super::{EditorFocus, Mode};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ExplorerPane {
    visible: Memo<bool>,
    width: Memo<u32>,
    drag_width: Signal<Option<u32>>,
    resizing: Signal<bool>,
}

pub(super) fn use_explorer_pane(visible: Memo<bool>, width: Memo<u32>) -> ExplorerPane {
    ExplorerPane {
        visible,
        width,
        drag_width: use_signal(|| None),
        resizing: use_signal(|| false),
    }
}

#[component]
pub(super) fn PaneWidth() -> Element {
    rsx! {
        div {
            class: "pointer-events-none absolute inset-x-0 top-0 h-0",
            onresize: move |event: Event<ResizeData>| {
                let Ok(size) = event.get_border_box_size() else {
                    return;
                };
                let _ = send(&ExplorerPanelViewportWidth {
                    px: size.width.max(0.0) as u32,
                });
            },
        }
    }
}

#[component]
pub(super) fn ExplorerSidebar(
    pane: ExplorerPane,
    caret_line: u32,
    view: ReadSignal<SidebarView>,
) -> Element {
    let keys = use_context::<FileKeys>();
    let open = (pane.visible)();
    let panel_width = (pane.drag_width)().unwrap_or_else(|| (pane.width)());
    let duration = Motion::LAYOUT_MS;
    let wrapper_width = if open { panel_width } else { 0 };
    let wrapper_style = format!(
        "--vmux-sidebar-motion-ms:{duration}ms;width:min({wrapper_width}px,32vw);min-width:0px;"
    );
    let panel_style = format!("width:min({panel_width}px,32vw);");
    let wrapper_class = if (pane.resizing)() {
        "relative z-[2] h-full shrink-0 [contain:layout_style] transition-none"
    } else {
        "relative z-[2] h-full shrink-0 [contain:layout_style] transition-[width] duration-[var(--vmux-sidebar-motion-ms)] ease-out motion-reduce:transition-none"
    };
    let panel_class = if open {
        "absolute inset-y-0 left-0 h-full translate-x-0 opacity-100 transition-[translate,opacity] duration-[var(--vmux-sidebar-motion-ms)] ease-out motion-reduce:transition-none"
    } else {
        "pointer-events-none absolute inset-y-0 left-0 h-full -translate-x-3 opacity-0 transition-[translate,opacity] duration-[var(--vmux-sidebar-motion-ms)] ease-out motion-reduce:transition-none"
    };
    rsx! {
        div {
            class: wrapper_class,
            style: "{wrapper_style}",
            onkeydown: move |event| {
                let _ = KeyClaimed::from((&keys.claim, &event, |_| false));
            },
            div { class: "absolute inset-0 overflow-hidden",
                div { class: "{panel_class}", style: "{panel_style}", ExplorerPanel { visible: pane.visible, caret_line, view } }
            }
            if open {
                ColumnResizeHandle {
                    active: (pane.resizing)(),
                    class: "group absolute inset-y-0 -right-1 z-[3] flex w-2 cursor-col-resize items-center justify-center".to_string(),
                    on_start: move |_| {
                        let mut resizing = pane.resizing;
                        resizing.set(true);
                    },
                }
            }
            if (pane.resizing)() {
                ResizeDragOverlay {
                    origin_x: 0.0,
                    origin_width: f64::from(panel_width),
                    min_width: f64::from(EXPLORER_MIN_WIDTH),
                    max_width: f64::from(EXPLORER_MAX_WIDTH),
                    absolute_x: true,
                    on_resize: move |width| {
                        let mut drag_width = pane.drag_width;
                        drag_width.set(Some(
                            (width as u32).clamp(EXPLORER_MIN_WIDTH, EXPLORER_MAX_WIDTH),
                        ));
                    },
                    on_commit: move |width| {
                        let px = (width as u32).clamp(EXPLORER_MIN_WIDTH, EXPLORER_MAX_WIDTH);
                        let mut resizing = pane.resizing;
                        let mut drag_width = pane.drag_width;
                        resizing.set(false);
                        drag_width.set(None);
                        let _ = send(&ExplorerPanelWidth { px });
                    },
                    on_cancel: move |_| {
                        let mut resizing = pane.resizing;
                        let mut drag_width = pane.drag_width;
                        resizing.set(false);
                        drag_width.set(None);
                    },
                }
            }
        }
    }
}

#[component]
pub(super) fn ExplorerToggleButton(pane: ExplorerPane, mode: Memo<Mode>) -> Element {
    let open = (pane.visible)();
    rsx! {
        PageSidebarToggle {
            open,
            label: translate("editor-toggle-explorer"),
            ontoggle: move |_| {
                let next = !(pane.visible)();
                let _ = send(&ExplorerPanelSetVisible { visible: next });
                if next {
                    return;
                }
                match mode() {
                    Mode::Text => <()>::from(FocusClaim::from(EditorFocus::FILE)),
                    Mode::Dir | Mode::Media(_) => <()>::from(FocusClaim::from(EditorFocus::CONTAINER)),
                }
            },
        }
    }
}
