#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_api::bookmark::{BookmarkAddRequest, BookmarkPinUrlRequest};
use vmux_ui::cn::cn;
use vmux_ui::components::browser::ExternalBrowserMenuItem;
use vmux_ui::components::context_menu::{ContextMenuContent, ContextMenuItem, ContextMenuTrigger};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::event::{TabCloseRequest, TabCreateRequest, TabStripRow};
use crate::ui::bookmark::LayoutContextMenu;
use crate::ui::stack::{StackIcon, StackTitle};
use crate::ui::tab_drag::TabDrag;
use crate::ui::window_drag::WindowDragRegion;

#[component]
pub(super) fn Tab(
    row: TabStripRow,
    index: usize,
    drag: TabDrag,
    #[props(default)] loading: bool,
) -> Element {
    let TabStripRow {
        tab,
        display_title,
        mut metadata,
    } = row;
    let visual = drag.visual(&tab.id, index);
    let id_switch = tab.id.clone();
    let id_close = tab.id.clone();
    let id_close_press = id_close.clone();
    let mut close_pressed = use_signal(|| false);
    let display_title = if display_title.is_empty() {
        translate("layout-tab")
    } else {
        display_title
    };
    let tooltip = display_title.clone();
    let is_active = drag.is_selected(&tab.id, tab.is_active);
    let skirt_classes = "relative \
        before:content-[''] before:absolute before:bottom-0 before:-left-2 before:h-2 before:w-2 before:pointer-events-none \
        before:[background:radial-gradient(circle_at_top_left,transparent_0,transparent_8px,var(--tab-bg)_8px)] \
        after:content-[''] after:absolute after:bottom-0 after:-right-2 after:h-2 after:w-2 after:pointer-events-none \
        after:[background:radial-gradient(circle_at_top_right,transparent_0,transparent_8px,var(--tab-bg)_8px)]";
    let cursor_classes = if is_active {
        "cursor-grab active:cursor-grabbing"
    } else {
        "cursor-pointer"
    };
    let tab_box_classes = cn([
        "group relative flex h-9 w-[var(--tab-width)] min-w-[var(--tab-width)] max-w-[var(--tab-width)] basis-[var(--tab-width)] shrink-0 grow-0 select-none items-start",
        cursor_classes,
    ]);
    let inactive_hover_classes = if visual.active() {
        ""
    } else {
        "bg-transparent hover:bg-foreground/[0.06] hover:text-foreground"
    };

    let trunc = StackTitle(&display_title).truncate_class();
    let (surface_style, surface_class, title_class, close_class) = if is_active {
        (
            "--tab-bg:var(--shell-surface);background-color:var(--shell-surface);border-bottom-width:0;"
                .to_string(),
            cn([
                skirt_classes,
                "mt-1 flex h-8 w-full items-center gap-2 rounded-t-md border-b-0 px-3",
            ]),
            cn([
                "min-w-0 flex-1",
                trunc,
                "text-ui font-medium text-foreground",
            ]),
            "flex h-4 w-4 cursor-pointer shrink-0 items-center justify-center rounded-sm opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100 hover:bg-foreground/10".to_string(),
        )
    } else {
        (
            String::new(),
            cn([
                "my-1 flex h-7 w-full items-center gap-2 rounded-lg px-3 text-muted-foreground",
                inactive_hover_classes,
            ]),
            cn([
                "min-w-0 flex-1",
                trunc,
                "text-ui",
            ]),
            "flex h-4 w-4 cursor-pointer shrink-0 items-center justify-center rounded-sm opacity-0 transition-opacity group-hover:opacity-100 focus-visible:opacity-100 hover:bg-foreground/10".to_string(),
        )
    };
    let tab_style = visual.style();
    let surface_style = format!(
        "{surface_style}transition-duration:{}ms;",
        vmux_ui::motion::Motion::LAYOUT_MS
    );
    let surface_class = cn([
        surface_class.as_str(),
        "transition-[background-color,color,height,border-radius] ease-out motion-reduce:transition-none",
    ]);

    if metadata.title.is_empty() {
        metadata.title = display_title.clone();
    }
    let bookmark_metadata = metadata;
    let pin_metadata = bookmark_metadata.clone();

    rsx! {
        LayoutContextMenu {
            ContextMenuTrigger { div {
            "data-vmux-motion-item": "tab-{tab.id}",
            class: "{tab_box_classes}",
            style: "{tab_style}",
            onpointerdown: {
                let source_id = tab.id.clone();
                move |event| {
                    drag.press(
                        &event,
                        source_id.clone(),
                        index,
                        is_active,
                    )
                }
            },
            onclick: move |event| {
                if drag.blocks_click(&id_switch) {
                    event.prevent_default();
                    event.stop_propagation();
                    return;
                }
                drag.activate(id_switch.clone());
            },
            WindowDragRegion {
                id: format!("tab-{}", tab.id),
                revision: index.to_string(),
                blocked: true,
                class: "pointer-events-none absolute inset-0",
                style: "",
            }
            div { class: "{surface_class}", style: "{surface_style}",
                div {
                    title: "{tooltip}",
                    class: "flex min-w-0 flex-1 items-center gap-2.5 overflow-hidden",
                    StackIcon {
                        loading,
                        icon: tab.icon.clone(),
                        url: tab.url.clone(),
                        title: display_title.clone(),
                    }
                    TabTitle { text: display_title.clone(), class: title_class.clone() }
                }
                if tab.is_done_unseen {
                    span { class: "size-2 shrink-0 rounded-full bg-warning ring-2 ring-background" }
                } else if !is_active && tab.has_bell_unseen {
                    span { class: "size-2 shrink-0 rounded-full bg-destructive ring-2 ring-background" }
                } else if !is_active && tab.has_silence_unseen {
                    span { class: "size-2 shrink-0 rounded-full bg-primary ring-2 ring-background" }
                } else if !is_active && tab.has_activity_unseen {
                    span { class: "size-2 shrink-0 rounded-full bg-warning/80 ring-2 ring-background" }
                }
                button {
                    r#type: "button",
                    aria_label: translate("layout-close-tab"),
                    title: translate("layout-close-tab"),
                    class: "{close_class}",
                    onpointerdown: move |evt: Event<PointerData>| {
                        evt.prevent_default();
                        evt.stop_propagation();
                        if evt.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary) {
                            close_pressed.set(true);
                            let _ = send(&TabCloseRequest { tab_id: Some(id_close_press.clone()) });
                        }
                    },
                    onpointercancel: move |_| close_pressed.set(false),
                    onmousedown: move |evt| {
                        evt.prevent_default();
                        evt.stop_propagation();
                    },
                    onclick: move |evt| {
                        evt.prevent_default();
                        evt.stop_propagation();
                        if close_pressed() { close_pressed.set(false); return; }
                        let _ = send(&TabCloseRequest {
                            tab_id: Some(id_close.clone()),
                        });
                    },
                    LineIconView { icon: LineIcon::X, class: "h-2.5 w-2.5".to_string() }
                }
            }
        }
            }
            ContextMenuContent { ContextMenuItem {
                    index: 0usize,
                    on_select: move |_: String| { let _ = send(&BookmarkAddRequest { metadata: bookmark_metadata.clone(), folder: None }); },
                    {translate("layout-bookmark")}
                }
                ContextMenuItem {
                    index: 1usize,
                    on_select: move |_: String| { let _ = send(&BookmarkPinUrlRequest { metadata: pin_metadata.clone() }); },
                    {translate("layout-pin")}
                }
                ExternalBrowserMenuItem { url: tab.url.clone(), index: 2usize }
            }
        }
    }
}

#[component]
fn TabTitle(text: String, class: String) -> Element {
    let mut viewport_width = use_signal(|| 0.0f64);
    let mut text_width = use_signal(|| 0.0f64);
    let mut hovering = use_signal(|| false);
    let distance = (text_width() - viewport_width()).max(0.0);
    let offset = if hovering() { -distance } else { 0.0 };
    let duration = if hovering() {
        (distance / 35.0 * 1000.0).max(120.0)
    } else {
        120.0
    };
    let delay = if hovering() && distance > 0.0 { 300 } else { 0 };
    rsx! {
        span {
            class: "min-w-0 flex-1 overflow-hidden {class}",
            onmouseenter: move |_| hovering.set(true),
            onmouseleave: move |_| hovering.set(false),
            onresize: move |event: Event<ResizeData>| {
                if let Ok(size) = event.get_border_box_size() {
                    viewport_width.set(size.width);
                }
            },
            span {
                class: "inline-block w-max whitespace-nowrap [transform:translateX(var(--tab-title-offset))] transition-transform duration-[var(--tab-title-duration)] delay-[var(--tab-title-delay)] ease-linear motion-reduce:transform-none motion-reduce:transition-none",
                style: "--tab-title-offset:{offset}px;--tab-title-duration:{duration}ms;--tab-title-delay:{delay}ms;",
                onresize: move |event: Event<ResizeData>| {
                    if let Ok(size) = event.get_border_box_size() {
                        text_width.set(size.width);
                    }
                },
                "{text}"
            }
        }
    }
}

#[component]
pub(super) fn NewTabButton() -> Element {
    let mut pressed = use_signal(|| false);
    rsx! {
        div { class: "relative h-6 w-6 shrink-0",
            "data-vmux-motion-item": "new-tab-button",
            WindowDragRegion {
                id: "new-tab",
                revision: String::new(),
                blocked: true,
                class: "pointer-events-none absolute inset-0",
                style: "",
            }
            button {
                r#type: "button",
                aria_label: translate("layout-new-tab"),
                title: translate("layout-new-tab"),
                class: "absolute inset-0 flex appearance-none cursor-pointer items-center justify-center rounded-md border-0 bg-foreground/[0.07] text-foreground/80 shadow-none outline-none transition-[background-color,transform] hover:bg-foreground/[0.12] hover:text-foreground active:scale-95 focus-visible:bg-foreground/[0.12]",
                onpointerdown: move |event: Event<PointerData>| {
                    if event.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary) {
                        pressed.set(true);
                        let _ = send(&TabCreateRequest);
                    }
                },
                onpointercancel: move |_| pressed.set(false),
                onclick: move |_| {
                    if pressed() { pressed.set(false); return; }
                    let _ = send(&TabCreateRequest);
                },
                LineIconView { icon: LineIcon::Plus, class: "h-4 w-4".to_string() }
            }
        }
    }
}
